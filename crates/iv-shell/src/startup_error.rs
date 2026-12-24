//! The window shown instead of the viewer when it cannot start: a release build has no console,
//! so a failure printed there would be silent.

use iv_i18n::t;
use gpui_kit::component::{
    ActiveTheme, TitleBar,
    button::{Button, ButtonVariants as _},
};
use gpui_kit::{
    App, Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    WindowBounds, div, px, size,
};

/// A message and a button that quits the app.
pub struct StartupError {
    message: SharedString,
}

impl StartupError {
    pub fn new(message: impl Into<SharedString>) -> Self {
        Self { message: message.into() }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn window_options(cx: &App) -> gpui_kit::WindowOptions {
        gpui_kit::WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(560.), px(400.)), cx))),
            app_id: Some(crate::APP_ID.to_owned()),
            ..TitleBar::window_options()
        }
    }
}

impl Render for StartupError {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(TitleBar::new().child(t("window.cannot_start")))
            .child(
                // a long path must stay readable, and the button reachable
                div()
                    .id("startup-error")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .child(self.message.clone()),
            )
            .child(
                div().flex().justify_end().p_4().child(
                    Button::new("startup-error-close")
                        .primary()
                        .label(t("common.close"))
                        .on_click(|_, _, cx| cx.quit()),
                ),
            )
    }
}
