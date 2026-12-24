//! The print sheet: where to print, how to lay the picture out, and a preview of the first sheet.

use iv_i18n::{t, tf};
use std::sync::Arc;

use gpui_kit::component::{
    ActiveTheme, Disableable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    form::{Field, Form},
    input::{Input, InputEvent, InputState},
    select::{Select, SelectEvent, SelectState},
    switch::Switch,
};
use gpui_kit::component::IndexPath;
use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Entity, IntoElement, ParentElement as _, Render, RenderImage,
    SharedString, Styled as _, Subscription, Task, WeakEntity, Window, div, img, px,
};
use image::{Frame as ImageFrame, RgbaImage};
use iv_core::{PixelBuffer, PrintBackend as _};
use iv_print::{Layout, MAX_COPIES, Margins, Orientation, Paper, PrintSettings, Scaling};

use crate::ViewerShell;
use crate::printing::render_preview;

/// The first line of the printer list: no printer, a file instead.
const SAVE_AS_PDF: &str = "print.save_as_pdf";

/// A drop-down of fixed choices.
type Choices = Entity<SelectState<Vec<SharedString>>>;

/// The preview takes at most this much of the sheet.
const PREVIEW_MAX: (f32, f32) = (260.0, 300.0);

enum Printers {
    Looking,
    Unavailable(String),
    Found(Vec<String>),
}

enum Preview {
    None,
    Drawn(Arc<RenderImage>, (u32, u32)),
    Failed(String),
}

pub(crate) struct PrintPanel {
    shell: WeakEntity<ViewerShell>,
    settings: PrintSettings,
    image: Arc<PixelBuffer>,
    name: String,
    printers: Printers,
    printer: Choices,
    paper: Choices,
    layout: Choices,
    fit: Choices,
    orientation: Choices,
    margins: Choices,
    copies: Entity<InputState>,
    sheets: Entity<InputState>,
    preview: Preview,
    /// The settings on screen are not drawn yet.
    drawing: bool,
    /// Replacing it drops an older preview that is still on its way.
    draw: Task<()>,
    _list: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl PrintPanel {
    pub(crate) fn new(
        shell: WeakEntity<ViewerShell>,
        settings: PrintSettings,
        image: Arc<PixelBuffer>,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let copies = cx.new(|cx| InputState::new(window, cx).default_value(settings.copies.to_string()));
        let sheets = cx.new(|cx| InputState::new(window, cx).placeholder(t("print.sheets_hint")).default_value(settings.sheets.clone()));
        let mut subscriptions = vec![
            cx.subscribe_in(&copies, window, |this, state, event, window, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(copies) = state.read(cx).value().trim().parse::<u32>()
                    && (1..=MAX_COPIES).contains(&copies)
                {
                    this.change(|s| s.copies = copies, window, cx);
                }
            }),
            cx.subscribe_in(&sheets, window, |this, state, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = state.read(cx).value().to_string();
                    this.change(|s| s.sheets = text, window, cx);
                }
            }),
        ];
        // the remembered printer is on screen before the system has listed any: the list says where Print goes
        let (lines, row) = printer_lines(settings.printer.as_slice(), settings.printer.as_ref());
        let printer = cx.new(|cx| SelectState::new(lines, Some(row), window, cx));
        subscriptions.push(cx.subscribe_in(&printer, window, |this, state, _: &SelectEvent<Vec<SharedString>>, _, cx| {
            // the sheets do not depend on where they go
            let state = state.read(cx);
            let file = state.selected_index(cx).is_none_or(|ix| ix.row == 0);
            this.settings.printer = state.selected_value().filter(|_| !file).map(ToString::to_string);
            cx.notify();
        }));
        let paper = choices(Paper::ALL, settings.paper, Paper::label, |s, c| s.paper = c, &mut subscriptions, window, cx);
        let layout = choices(Layout::ALL, settings.layout, Layout::label, |s, c| s.layout = c, &mut subscriptions, window, cx);
        let fit = choices(Scaling::ALL, settings.scaling, Scaling::label, |s, c| s.scaling = c, &mut subscriptions, window, cx);
        let orientation = choices(Orientation::ALL, settings.orientation, Orientation::label, |s, c| s.orientation = c, &mut subscriptions, window, cx);
        let margins = choices(Margins::ALL, settings.margins, Margins::label, |s, c| s.margins = c, &mut subscriptions, window, cx);
        subscriptions.push(cx.on_release(|this, cx| {
            if let Preview::Drawn(image, _) = std::mem::replace(&mut this.preview, Preview::None) {
                cx.drop_image(image, None);
            }
        }));
        let list = cx.spawn_in(window, async move |this: WeakEntity<Self>, cx: &mut AsyncWindowContext| {
            let found = cx.background_spawn(async { crate::printing::SystemPrinter::default().printers().map_err(|e| e.to_string()) }).await;
            this.update_in(cx, |this, window, cx| this.listed(found, window, cx)).ok();
        });
        let mut panel = Self {
            shell,
            settings,
            image,
            name,
            printers: Printers::Looking,
            printer,
            paper,
            layout,
            fit,
            orientation,
            margins,
            copies,
            sheets,
            preview: Preview::None,
            drawing: true,
            draw: Task::ready(()),
            _list: list,
            _subscriptions: subscriptions,
        };
        panel.redraw(window, cx);
        panel
    }

    fn listed(&mut self, found: Result<Vec<String>, String>, window: &mut Window, cx: &mut Context<Self>) {
        self.printers = match found {
            Ok(names) => Printers::Found(names),
            Err(e) => Printers::Unavailable(e),
        };
        // a remembered printer that is gone
        let there = matches!(&self.printers, Printers::Found(names) if self.settings.printer.as_ref().is_some_and(|p| names.contains(p)));
        if !there {
            self.settings.printer = None;
        }
        let names = match &self.printers {
            Printers::Found(names) => names.as_slice(),
            _ => &[],
        };
        let (lines, row) = printer_lines(names, self.settings.printer.as_ref());
        self.printer.update(cx, |state, cx| {
            state.set_items(lines, window, cx);
            state.set_selected_index(Some(row), window, cx);
        });
        cx.notify();
    }

    fn change(&mut self, edit: impl FnOnce(&mut PrintSettings), window: &mut Window, cx: &mut Context<Self>) {
        let before = self.settings.clone();
        edit(&mut self.settings);
        if self.settings != before {
            self.redraw(window, cx);
        }
    }

    fn redraw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drawing = true;
        let (settings, image, name) = (self.settings.clone(), self.image.clone(), self.name.clone());
        self.draw = cx.spawn_in(window, async move |this: WeakEntity<Self>, cx: &mut AsyncWindowContext| {
            let drawn = cx
                .background_spawn(async move {
                    let sheet = render_preview(&settings, &image, &name).map_err(|e| e.to_string())?;
                    let size = (sheet.width(), sheet.height());
                    let mut bgra = sheet.data().to_vec();
                    for pixel in bgra.as_chunks_mut::<4>().0 {
                        pixel.swap(0, 2);
                    }
                    let buffer = RgbaImage::from_raw(size.0, size.1, bgra).ok_or_else(|| t("print.bad_preview"))?;
                    Ok::<_, String>((Arc::new(RenderImage::new([ImageFrame::new(buffer)])), size))
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let next = match drawn {
                    Ok((image, size)) => Preview::Drawn(image, size),
                    Err(e) => Preview::Failed(e),
                };
                if let Preview::Drawn(old, _) = std::mem::replace(&mut this.preview, next) {
                    let _ = window.drop_image(old);
                }
                this.drawing = false;
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn print(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.settings.clone();
        if let Some(shell) = self.shell.upgrade() {
            shell.update(cx, |s, cx| s.run_print(settings, cx));
        }
        window.close_sheet(cx);
    }

    fn switch(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        set: fn(&mut PrintSettings, bool),
        cx: &mut Context<Self>,
    ) -> Switch {
        Switch::new(id)
            .label(label)
            .checked(on)
            .on_change(cx.listener(move |this, on: &bool, window, cx| this.change(|s| set(s, *on), window, cx)))
    }

    fn preview(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        match &self.preview {
            Preview::Drawn(image, (w, h)) => {
                let scale = (PREVIEW_MAX.0 / *w as f32).min(PREVIEW_MAX.1 / *h as f32).min(1.0);
                div().flex().justify_center().child(
                    div().border_1().border_color(cx.theme().border).child(img(image.clone()).w(px(*w as f32 * scale)).h(px(*h as f32 * scale))),
                )
            }
            Preview::Failed(e) => div().text_color(cx.theme().danger).child(e.clone()),
            Preview::None => div().text_color(cx.theme().muted_foreground).child(t("print.preparing_preview")),
        }
    }
}

/// The lines of the printer list, the file first, and the line of `chosen`.
fn printer_lines(names: &[String], chosen: Option<&String>) -> (Vec<SharedString>, IndexPath) {
    let row = chosen.and_then(|p| names.iter().position(|n| n == p)).map_or(0, |i| i + 1);
    let lines = std::iter::once(t(SAVE_AS_PDF).into()).chain(names.iter().map(|n| n.clone().into())).collect();
    (lines, IndexPath::new(row))
}

/// A drop-down over `all` that shows `chosen` and writes what is picked into the settings.
fn choices<T: Copy + PartialEq + 'static>(
    all: &'static [T],
    chosen: T,
    label: fn(T) -> &'static str,
    set: fn(&mut PrintSettings, T),
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<PrintPanel>,
) -> Choices {
    let lines: Vec<SharedString> = all.iter().map(|&c| t(label(c)).into()).collect();
    let row = all.iter().position(|&c| c == chosen).map(IndexPath::new);
    let state = cx.new(|cx| SelectState::new(lines, row, window, cx));
    subscriptions.push(cx.subscribe_in(&state, window, move |this, state, _: &SelectEvent<Vec<SharedString>>, window, cx| {
        if let Some(&choice) = state.read(cx).selected_index(cx).and_then(|ix| all.get(ix.row)) {
            this.change(|s| set(s, choice), window, cx);
        }
    }));
    state
}

impl Render for PrintPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.settings.clone();
        let note = match &self.printers {
            Printers::Looking => Some(t("print.looking").to_owned()),
            Printers::Unavailable(e) => Some(tf("print.unavailable", &[("error", &e)])),
            Printers::Found(names) if names.is_empty() => Some(t("print.none_found").to_owned()),
            Printers::Found(_) => None,
        };
        let mut printer = div().flex().flex_col().gap_1().child(Select::new(&self.printer).id("print-printer").accessibility_label(t("print.printer")));
        if let Some(note) = note {
            printer = printer.child(div().text_color(cx.theme().muted_foreground).child(note));
        }
        let contact = s.layout == Layout::ContactSheet;
        let switches = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.switch("print-fill", t("print.fill_sheet"), s.fill_sheet, |s, on| s.fill_sheet = on, cx))
            .child(self.switch("print-grayscale", t("print.grayscale"), s.grayscale, |s, on| s.grayscale = on, cx))
            .child(self.switch("print-turn", t("print.auto_turn"), s.auto_turn, |s, on| s.auto_turn = on, cx))
            .child(self.switch("print-names", t("print.file_names"), s.prints_names(), |s, on| s.file_names = on, cx).disabled(contact));
        let ready = !self.drawing && matches!(self.preview, Preview::Drawn(..));
        let action = t(if s.printer.is_some() { "common.print" } else { "print.save_as_pdf_button" });
        div().child(
            Form::new()
                .child(Field::new().label(t("print.printer")).child(printer))
                .child(Field::new().label(t("print.paper")).child(Select::new(&self.paper).id("print-paper").accessibility_label(t("print.paper"))))
                .child(Field::new().label(t("print.layout")).child(Select::new(&self.layout).id("print-layout").accessibility_label(t("print.layout"))))
                .child(Field::new().label(t("print.fit")).child(Select::new(&self.fit).id("print-fit").accessibility_label(t("print.fit"))))
                .child(Field::new().label(t("print.orientation")).child(Select::new(&self.orientation).id("print-orientation").accessibility_label(t("print.orientation"))))
                .child(Field::new().label(t("print.margins")).child(Select::new(&self.margins).id("print-margins").accessibility_label(t("print.margins"))))
                .child(Field::new().label(t("print.copies")).child(Input::new(&self.copies)))
                .child(Field::new().label(t("print.sheets")).child(Input::new(&self.sheets)))
                .child(Field::new().label_indent(false).child(switches))
                .child(Field::new().label_indent(false).child(self.preview(cx)))
                .child(
                    Field::new().label_indent(false).child(
                        Button::new("print-run")
                            .primary()
                            .label(action)
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| this.print(window, cx))),
                    ),
                ),
        )
    }
}
