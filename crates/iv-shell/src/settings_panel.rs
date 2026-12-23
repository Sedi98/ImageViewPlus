//! The settings sheet: sort order, backdrop, zoom speed, the finer points of HDR tone mapping and
//! the hotkey list. Mode and exposure are next to the picture (`hdr_panel`).
//! Owns only what is on screen (slider/input state, which hotkey is being captured); the
//! settings themselves live in `ViewerShell`, which applies and saves them.

use gpui_kit::component::{
    ActiveTheme,
    Sizable as _,
    button::{Button, ButtonVariants as _},
    form::{Field, Form},
    input::{Input, InputEvent, InputState},
    slider::{Slider, SliderEvent, SliderState, SliderValue},
    switch::Switch,
};
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, Keystroke, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, WeakEntity, Window, div,
};
use iv_config::{Config, ZOOM_SPEED_RANGE, color_to_hex, parse_color};
use iv_hdr::ToneOptions;
use iv_keys::{ACTIONS, Hotkey, UNBOUND};

use crate::ViewerShell;

fn ranged((min, max): (f64, f64), step: f32, value: f64) -> SliderState {
    slider(min as f32, max as f32, step, value)
}

fn slider(min: f32, max: f32, step: f32, value: f64) -> SliderState {
    SliderState::new().min(min).max(max).step(step).default_value(SliderValue::Single(value as f32))
}

fn single(value: &SliderValue) -> f64 {
    match *value {
        SliderValue::Single(v) => f64::from(v),
        SliderValue::Range(_, end) => f64::from(end),
    }
}

pub struct SettingsPanel {
    shell: WeakEntity<ViewerShell>,
    /// Mirror of the shell's config, refreshed after every edit.
    config: Config,
    white: Entity<SliderState>,
    compression: Entity<SliderState>,
    saturation: Entity<SliderState>,
    zoom_speed: Entity<SliderState>,
    background: Entity<InputState>,
    background_ok: bool,
    /// The action whose hotkey the next key press will set.
    capturing: Option<&'static str>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPanel {
    pub fn new(
        shell: WeakEntity<ViewerShell>,
        config: Config,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = config.tone_map;
        let white = cx.new(|_| ranged(ToneOptions::WHITE_NITS_RANGE, 1.0, t.white_nits));
        let compression = cx.new(|_| ranged(ToneOptions::COMPRESSION_RANGE, 0.05, t.compression));
        let saturation = cx.new(|_| ranged(ToneOptions::SATURATION_RANGE, 0.05, t.saturation));
        let zoom_speed = cx.new(|_| {
            slider(ZOOM_SPEED_RANGE.0 as f32, ZOOM_SPEED_RANGE.1 as f32, 0.1, config.zoom_speed)
        });
        let hex = config.background.map(color_to_hex).unwrap_or_default();
        let background = cx.new(|cx| InputState::new(window, cx).placeholder("Follows the theme").default_value(hex));

        let mut subscriptions = Vec::new();
        // `Change` previews while dragging; `Release` saves once.
        type Edit = fn(&mut Config, f64);
        let sliders: [(&Entity<SliderState>, Edit); 4] = [
            (&white, |c, v| c.tone_map.white_nits = v),
            (&compression, |c, v| c.tone_map.compression = v),
            (&saturation, |c, v| c.tone_map.saturation = v),
            (&zoom_speed, |c, v| c.zoom_speed = v),
        ];
        for (state, edit) in sliders {
            subscriptions.push(cx.subscribe_in(state, window, move |this, _, event, _, cx| {
                let (value, save) = match event {
                    SliderEvent::Change(v) => (single(v), false),
                    SliderEvent::Release(v) => (single(v), true),
                };
                this.edit(save, |c| edit(c, value), cx);
            }));
        }
        subscriptions.push(cx.subscribe_in(&background, window, |this, state, event, _, cx| {
            match event {
                InputEvent::Change => {
                    let text = state.read(cx).value().to_string();
                    this.set_background_text(&text, false, cx);
                }
                InputEvent::Blur | InputEvent::PressEnter { .. } => {
                    let text = state.read(cx).value().to_string();
                    this.set_background_text(&text, true, cx);
                }
                InputEvent::Focus => {}
            }
        }));

        Self {
            shell,
            config,
            white,
            compression,
            saturation,
            zoom_speed,
            background,
            background_ok: true,
            capturing: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Change the config through the shell (which applies it, and saves when `save`), then
    /// mirror the result.
    fn edit(&mut self, save: bool, f: impl FnOnce(&mut Config), cx: &mut Context<Self>) {
        let Some(shell) = self.shell.upgrade() else { return };
        shell.update(cx, |shell, cx| {
            if save {
                shell.update_config(f, cx);
            } else {
                shell.preview_config(f, cx);
            }
        });
        self.config = shell.read(cx).config().clone();
        cx.notify();
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn capturing(&self) -> Option<&'static str> {
        self.capturing
    }

    pub fn background_is_valid(&self) -> bool {
        self.background_ok
    }

    pub fn set_checkerboard(&mut self, on: bool, cx: &mut Context<Self>) {
        self.edit(true, |c| c.show_checkerboard = on, cx);
    }

    pub fn set_sort_descending(&mut self, on: bool, cx: &mut Context<Self>) {
        self.edit(true, |c| c.sort_descending = on, cx);
    }

    /// `#RRGGBB`, or nothing to follow the theme; other text is flagged and changes nothing.
    pub fn set_background_text(&mut self, text: &str, save: bool, cx: &mut Context<Self>) {
        let parsed = if text.trim().is_empty() { Some(None) } else { parse_color(text).map(Some) };
        match parsed {
            Some(color) => {
                self.background_ok = true;
                self.edit(save, |c| c.background = color, cx);
            }
            None => {
                self.background_ok = false;
                cx.notify();
            }
        }
    }

    /// The next key press becomes the hotkey of `action`.
    pub fn begin_capture(&mut self, action: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.capturing = Some(action);
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Feed a key press while capturing. Esc cancels, Backspace/Delete unbind the action, any
    /// other key with its modifiers becomes the hotkey. Returns whether the press was used.
    pub fn capture(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(action) = self.capturing else { return false };
        let m = &keystroke.modifiers;
        let plain = !(m.control || m.alt || m.shift);
        match keystroke.key.as_str() {
            "escape" if plain => {}
            "backspace" | "delete" if plain => self.set_hotkey(action, Some(UNBOUND.to_owned()), cx),
            key => match Hotkey::from_keystroke(m.control, m.alt, m.shift, key) {
                Some(hk) => self.set_hotkey(action, Some(hk.to_string()), cx),
                None => return true, // a modifier on its own: keep waiting for the real key
            },
        }
        self.capturing = None;
        cx.notify();
        true
    }

    /// `Some(text)` sets the hotkey ("None" unbinds); `None` restores the action's default.
    pub fn set_hotkey(&mut self, action: &'static str, text: Option<String>, cx: &mut Context<Self>) {
        self.edit(
            true,
            |c| match text {
                Some(t) => {
                    c.hotkeys.insert(action.to_owned(), t);
                }
                None => {
                    c.hotkeys.remove(action);
                }
            },
            cx,
        );
    }

    fn value_label(value: f64, digits: usize) -> SharedString {
        format!("{value:.digits$}").into()
    }

    fn slider_row(
        &self,
        label: &'static str,
        state: &Entity<SliderState>,
        value: f64,
        digits: usize,
    ) -> Field {
        Field::new().label(label).child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex_1().child(Slider::new(state).accessibility_label(label)))
                .child(div().w_12().child(Self::value_label(value, digits))),
        )
    }

    fn hotkey_rows(&self, cx: &mut Context<Self>) -> Vec<Field> {
        let resolved = self
            .shell
            .upgrade()
            .map(|s| s.read(cx).hotkeys().clone())
            .unwrap_or_default();
        ACTIONS
            .iter()
            .map(|def| {
                let keys = resolved.for_action(def.id);
                let text = if self.capturing == Some(def.id) {
                    "Press keys… (Esc cancels, Delete unbinds)".to_owned()
                } else if keys.is_empty() {
                    "Unbound".to_owned()
                } else {
                    keys.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(", ")
                };
                let id = def.id;
                Field::new().label(def.label).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new(SharedString::from(format!("hotkey-{id}")))
                                .label(text)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.begin_capture(id, window, cx)
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("hotkey-reset-{id}")))
                                .ghost()
                                .small()
                                .label("Reset")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_hotkey(id, None, cx)
                                })),
                        ),
                )
            })
            .collect()
    }

    fn conflict_notes(&self, cx: &mut Context<Self>) -> Vec<String> {
        let Some(shell) = self.shell.upgrade() else { return Vec::new() };
        let label = |id: &str| ACTIONS.iter().find(|a| a.id == id).map_or(id.to_owned(), |a| a.label.to_owned());
        let shell = shell.read(cx);
        let mut notes: Vec<String> = shell
            .hotkeys()
            .conflicts
            .iter()
            .map(|c| {
                format!("{} is used by {}, so {} lost it.", c.hotkey, label(c.kept), label(c.dropped))
            })
            .collect();
        notes.extend(
            shell.hotkeys().ignored.iter().map(|(id, text)| format!("Ignored {id}: \"{text}\".")),
        );
        notes
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.config.tone_map;
        let notes = self.conflict_notes(cx);

        let tone = Form::new()
            .child(self.slider_row("Reference white (nits)", &self.white, t.white_nits, 0))
            .child(self.slider_row("Highlight compression", &self.compression, t.compression, 2))
            .child(self.slider_row("Saturation", &self.saturation, t.saturation, 2));

        let mut background = Field::new().label("Background").child(Input::new(&self.background));
        if !self.background_ok {
            background =
                background.child(div().text_color(cx.theme().danger).child("Use the form #RRGGBB."));
        }

        let view = Form::new()
            .child(
                Field::new().label_indent(false).child(
                    Switch::new("checkerboard")
                        .label("Checkerboard behind transparent pixels")
                        .checked(self.config.show_checkerboard)
                        .on_change(cx.listener(|this, on: &bool, _, cx| this.set_checkerboard(*on, cx))),
                ),
            )
            .child(background)
            .child(
                Field::new().label_indent(false).child(
                    Switch::new("sort-descending")
                        .label("Sort images in descending order")
                        .checked(self.config.sort_descending)
                        .on_change(cx.listener(|this, on: &bool, _, cx| this.set_sort_descending(*on, cx))),
                ),
            )
            .child(self.slider_row("Zoom speed", &self.zoom_speed, self.config.zoom_speed, 1));

        let heading = |text: &'static str| div().pt_2().text_color(cx.theme().muted_foreground).child(text);
        div()
            .id("settings-panel")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                if this.capture(&e.keystroke, cx) {
                    cx.stop_propagation();
                }
            }))
            .flex()
            .flex_col()
            .gap_3()
            .child(heading("View"))
            .child(view)
            .child(heading("Advanced HDR"))
            .child(tone)
            .child(heading("Keyboard shortcuts"))
            .child(Form::new().children(self.hotkey_rows(cx)))
            .children(notes.into_iter().map(|n| div().text_color(cx.theme().muted_foreground).child(n)))
    }
}
