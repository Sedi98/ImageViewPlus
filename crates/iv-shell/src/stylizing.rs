//! Choosing a filter of the Stylize tab, and the small pictures that show what each one does. A
//! choice is one step of the edit, measured on the same base as the other choices: filters replace
//! one another instead of piling up.

use iv_i18n::t;
use std::sync::{Arc, Weak};

use gpui_kit::{AppContext as _, AsyncApp, Context, RenderImage, WeakEntity, Window};
use image::{Frame as ImageFrame, RgbaImage};

use iv_core::PixelBuffer;
use iv_hdr::ToneOptions;
use iv_tools::stylize::{Filter, stylize};

use crate::edit_panel::EditTab;
use crate::preview::Previewed;
use crate::thumbnails::filtered;
use crate::viewer_shell::ViewerShell;

pub(crate) struct Stylizing {
    pub(crate) tool: Previewed<Filter>,
    /// Whether the Filters section is open, and shows all of them.
    pub(crate) open: bool,
    pub(crate) all: bool,
    pub(crate) tiles: Option<Tiles>,
}

/// The base picture in every filter, small.
pub(crate) struct Tiles {
    base: Weak<PixelBuffer>,
    tone: ToneOptions,
    /// In the order of [`Filter::ALL`]; empty while they are being made.
    pub(crate) images: Vec<Arc<RenderImage>>,
}

impl Tiles {
    fn are_of(&self, base: *const PixelBuffer, tone: ToneOptions) -> bool {
        self.base.as_ptr() == base && self.tone == tone
    }
}

impl Default for Stylizing {
    fn default() -> Self {
        Self { tool: Previewed::default(), open: true, all: true, tiles: None }
    }
}

impl ViewerShell {
    /// The filter chosen: the one being applied, else the one of the picture on screen.
    pub fn filter(&self) -> Filter {
        self.stylizing.tool.value_of(self.current.as_ref())
    }

    /// Whether the small pictures of the filters are there (tests).
    pub fn has_filter_tiles(&self) -> bool {
        self.stylizing.tiles.as_ref().is_some_and(|t| !t.images.is_empty())
    }

    /// Give the picture the look of `filter`, in place of the one it has. The screen changes when
    /// the whole picture is done; the choice shows at once.
    pub fn choose_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        let may = self.editing.is_some() && self.edit_tab == EditTab::Stylize && !self.is_comparing();
        if !may || self.pending.is_some() || filter == self.filter() {
            return;
        }
        let Some(current) = self.current.clone() else { return };
        let base = self.stylizing.tool.base_for(&current);
        self.stylizing.tool.show(filter, (base.width(), base.height()));
        self.apply_preview(|this| &mut this.stylizing.tool, stylize, t("status.cannot_filter"), cx);
        cx.notify();
    }

    /// Make the small pictures when the open tab needs other ones, off the UI thread.
    pub(crate) fn sync_filter_tiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.current.clone().filter(|_| self.editing.is_some()) else {
            self.drop_filter_tiles(window, cx);
            return;
        };
        if self.edit_tab != EditTab::Stylize {
            return;
        }
        let base = self.stylizing.tool.base_of(&current);
        let tone = self.tone();
        if self.stylizing.tiles.as_ref().is_some_and(|t| t.are_of(Arc::as_ptr(&base), tone)) {
            return;
        }
        self.drop_filter_tiles(window, cx);
        self.stylizing.tiles = Some(Tiles { base: Arc::downgrade(&base), tone, images: Vec::new() });
        let hdr = self.hdr;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let of = Arc::downgrade(&base);
            let small = cx.background_spawn(async move { filtered(&base, hdr, &tone) }).await;
            this.update(cx, |this, cx| {
                let Some(tiles) = &mut this.stylizing.tiles else { return };
                if !tiles.are_of(of.as_ptr(), tone) {
                    return;
                }
                tiles.images = small
                    .into_iter()
                    .filter_map(|t| RgbaImage::from_raw(t.width, t.height, t.bgra))
                    .map(|buffer| Arc::new(RenderImage::new([ImageFrame::new(buffer)])))
                    .collect();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn drop_filter_tiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for image in self.stylizing.tiles.take().into_iter().flat_map(|t| t.images) {
            // frees the copy on the GPU as well
            cx.drop_image(image, Some(&mut *window));
        }
    }
}
