//! What "Save as" asks before the system's file dialog, which cannot offer it: the format, and how
//! much a JPEG may lose.

use gpui_kit::component::{ActiveTheme, Sizable as _, button::{Button, ButtonVariants as _}};
use gpui_kit::{Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Window, div};
use iv_codecs::{JPEG_QUALITY, SaveFormat};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SaveChoice {
    pub format: SaveFormat,
    /// Used for JPEG only.
    pub quality: u8,
}

impl Default for SaveChoice {
    fn default() -> Self {
        Self { format: SaveFormat::Png, quality: JPEG_QUALITY }
    }
}

const FORMATS: &[(SaveFormat, &str, &str)] = &[
    (SaveFormat::Png, "save-png", "PNG"),
    (SaveFormat::Jpeg, "save-jpeg", "JPEG"),
    (SaveFormat::WebP, "save-webp", "WebP"),
    (SaveFormat::Bmp, "save-bmp", "BMP"),
];

const QUALITIES: &[(u8, &str, &str)] = &[
    (60, "quality-60", "Low (60)"),
    (80, "quality-80", "Good (80)"),
    (JPEG_QUALITY, "quality-high", "High (92)"),
    (100, "quality-100", "Best (100)"),
];

pub(crate) struct SavePanel {
    pub choice: SaveChoice,
    /// The dialog focuses the first thing that can be: this, not a choice button, so Enter goes
    /// on to the dialog's own action. Tab still reaches the buttons.
    focus: FocusHandle,
}

impl SavePanel {
    pub fn new(choice: SaveChoice, cx: &mut Context<Self>) -> Self {
        Self { choice, focus: cx.focus_handle().tab_stop(true) }
    }
}

impl Render for SavePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut formats = div().flex().flex_wrap().gap_1();
        for &(format, id, label) in FORMATS {
            let b = Button::new(id).small().label(label).on_click(cx.listener(move |this, _, _, cx| {
                this.choice.format = format;
                cx.notify();
            }));
            formats = formats.child(if self.choice.format == format { b.primary() } else { b });
        }
        let note = match self.choice.format {
            SaveFormat::Png => "Keeps every pixel.",
            SaveFormat::Jpeg => "Smaller files; some detail is lost, and transparency becomes white.",
            SaveFormat::WebP => "Lossless: keeps every pixel.",
            SaveFormat::Bmp => "Uncompressed.",
        };
        let mut body = div().id("save-options").track_focus(&self.focus).flex().flex_col().gap_2().pt_2().child(formats);
        if self.choice.format == SaveFormat::Jpeg {
            let mut qualities = div().flex().flex_wrap().gap_1();
            for &(quality, id, label) in QUALITIES {
                let b = Button::new(id).small().label(label).on_click(cx.listener(move |this, _, _, cx| {
                    this.choice.quality = quality;
                    cx.notify();
                }));
                qualities = qualities.child(if self.choice.quality == quality { b.primary() } else { b });
            }
            body = body.child(qualities);
        }
        body.child(div().text_color(cx.theme().muted_foreground).child(note))
    }
}
