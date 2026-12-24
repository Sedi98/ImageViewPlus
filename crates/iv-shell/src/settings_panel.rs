//! The settings sheet: theme, sort order, backdrop, zoom speed, the finer points of HDR tone mapping and
//! the hotkey list. Mode and exposure are next to the picture (`hdr_panel`).
//! Owns only what is on screen (slider/input state, which hotkey is being captured); the
//! settings themselves live in `ViewerShell`, which applies and saves them.

use iv_i18n::{t, tf};
use gpui_kit::component::{
    ActiveTheme,
    IndexPath,
    Sizable as _,
    button::{Button, ButtonVariants as _},
    form::{Field, Form},
    input::{Input, InputEvent, InputState},
    select::{Select, SelectEvent, SelectState},
    slider::{Slider, SliderEvent, SliderState, SliderValue},
    switch::Switch,
};
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, Keystroke, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, WeakEntity, Window, div,
};
use iv_config::{Config, ThemeChoice, ZOOM_SPEED_RANGE, color_to_hex, parse_color};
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

fn theme_name(choice: ThemeChoice) -> &'static str {
    t(match choice {
        ThemeChoice::System => "settings.theme_system",
        ThemeChoice::Light => "settings.theme_light",
        ThemeChoice::Dark => "settings.theme_dark",
    })
}

pub struct SettingsPanel {
    shell: WeakEntity<ViewerShell>,
    /// Mirror of the shell's config, refreshed after every edit.
    config: Config,
    theme: Entity<SelectState<Vec<SharedString>>>,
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
        let tone = config.tone_map;
        let names: Vec<SharedString> = ThemeChoice::ALL.iter().map(|&c| theme_name(c).into()).collect();
        let row = ThemeChoice::ALL.iter().position(|&c| c == config.theme).map(IndexPath::new);
        let theme = cx.new(|cx| SelectState::new(names, row, window, cx));
        let white = cx.new(|_| ranged(ToneOptions::WHITE_NITS_RANGE, 1.0, tone.white_nits));
        let compression = cx.new(|_| ranged(ToneOptions::COMPRESSION_RANGE, 0.05, tone.compression));
        let saturation = cx.new(|_| ranged(ToneOptions::SATURATION_RANGE, 0.05, tone.saturation));
        let zoom_speed = cx.new(|_| {
            slider(ZOOM_SPEED_RANGE.0 as f32, ZOOM_SPEED_RANGE.1 as f32, 0.1, config.zoom_speed)
        });
        let hex = config.background.map(color_to_hex).unwrap_or_default();
        let background = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings.background_hint")).default_value(hex));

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

        subscriptions.push(cx.subscribe_in(&theme, window, |this, _, event, _, cx| {
            let SelectEvent::<Vec<SharedString>>::Confirm(name) = event;
            let choice = |n: &SharedString| ThemeChoice::ALL.into_iter().find(|&c| theme_name(c) == n.as_ref());
            if let Some(choice) = name.as_ref().and_then(choice) {
                this.set_theme(choice, cx);
            }
        }));

        Self {
            shell,
            config,
            theme,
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

    pub fn set_theme(&mut self, theme: ThemeChoice, cx: &mut Context<Self>) {
        self.edit(true, |c| c.theme = theme, cx);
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
                    t("settings.press_keys").to_owned()
                } else if keys.is_empty() {
                    t("settings.unbound").to_owned()
                } else {
                    keys.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(", ")
                };
                let id = def.id;
                Field::new().label(t(def.text_key)).child(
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
                                .label(t("common.reset"))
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
        let label = |id: &str| ACTIONS.iter().find(|a| a.id == id).map_or(id.to_owned(), |a| t(a.text_key).to_owned());
        let shell = shell.read(cx);
        let mut notes: Vec<String> = shell
            .hotkeys()
            .conflicts
            .iter()
            .map(|c| {
                tf("settings.conflict", &[("key", &c.hotkey), ("kept", &label(c.kept)), ("dropped", &label(c.dropped))])
            })
            .collect();
        notes.extend(
            shell.hotkeys().ignored.iter().map(|(id, text)| tf("settings.ignored", &[("id", id), ("text", text)])),
        );
        notes
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tone_map = self.config.tone_map;
        let notes = self.conflict_notes(cx);

        let tone = Form::new()
            .child(self.slider_row(t("settings.reference_white"), &self.white, tone_map.white_nits, 0))
            .child(self.slider_row(t("settings.compression"), &self.compression, tone_map.compression, 2))
            .child(self.slider_row(t("common.saturation"), &self.saturation, tone_map.saturation, 2));

        let mut background = Field::new().label(t("settings.background")).child(Input::new(&self.background));
        if !self.background_ok {
            background =
                background.child(div().text_color(cx.theme().danger).child(t("settings.bad_color")));
        }

        let view = Form::new()
            .child(Field::new().label(t("settings.theme")).child(Select::new(&self.theme).id("settings-theme").accessibility_label(t("settings.theme"))))
            .child(
                Field::new().label_indent(false).child(
                    Switch::new("checkerboard")
                        .label(t("settings.checkerboard"))
                        .checked(self.config.show_checkerboard)
                        .on_change(cx.listener(|this, on: &bool, _, cx| this.set_checkerboard(*on, cx))),
                ),
            )
            .child(background)
            .child(
                Field::new().label_indent(false).child(
                    Switch::new("sort-descending")
                        .label(t("settings.sort_descending"))
                        .checked(self.config.sort_descending)
                        .on_change(cx.listener(|this, on: &bool, _, cx| this.set_sort_descending(*on, cx))),
                ),
            )
            .child(self.slider_row(t("settings.zoom_speed"), &self.zoom_speed, self.config.zoom_speed, 1));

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
            .child(heading(t("settings.view")))
            .child(view)
            .child(heading(t("settings.advanced_hdr")))
            .child(tone)
            .child(heading(t("settings.shortcuts")))
            .child(Form::new().children(self.hotkey_rows(cx)))
            .children(notes.into_iter().map(|n| div().text_color(cx.theme().muted_foreground).child(n)))
    }
}
