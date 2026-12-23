//! The row of thumbnails under the image. Only the cells on screen are built, and only their
//! thumbnails are made, one file at a time on a worker thread.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{ActiveTheme as _, h_virtual_list, VirtualListScrollHandle};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AppContext as _, AsyncApp, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Render,
    RenderImage, ScrollStrategy, ScrollEvent, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Task, TestSupportExt as _, WeakEntity, Window, div, img, px, size,
};
use image::{Frame as ImageFrame, RgbaImage};
use iv_core::Decoders;
use iv_hdr::ToneOptions;

use crate::thumbnails::{self, Cache};
use crate::viewer_shell::{ViewerShell, file_name};

/// Height of the strip.
const HEIGHT: f32 = 72.;
/// Width of one cell, the gap to its neighbour included.
const CELL: f32 = 76.;
/// Memory the thumbnails may take: some 250 of them.
const BUDGET: usize = 16 * 1024 * 1024;
/// Cells beyond each edge of the view that are prepared ahead.
const MARGIN: usize = 4;

pub struct Filmstrip {
    shell: WeakEntity<ViewerShell>,
    decoders: Arc<Decoders>,
    files: Arc<Vec<PathBuf>>,
    current: usize,
    tone: ToneOptions,
    cache: Cache<Arc<RenderImage>>,
    /// The cells last asked for by the list.
    visible: Range<usize>,
    /// Makes the missing thumbnails; `None` when there is nothing to do.
    worker: Option<Task<()>>,
    scroll: VirtualListScrollHandle,
}

impl Filmstrip {
    pub(crate) fn new(shell: WeakEntity<ViewerShell>, decoders: Arc<Decoders>) -> Self {
        Self {
            shell,
            decoders,
            files: Arc::default(),
            current: 0,
            tone: ToneOptions::default(),
            cache: Cache::new(BUDGET),
            visible: 0..0,
            worker: None,
            scroll: VirtualListScrollHandle::new(),
        }
    }

    /// Follow the folder and the tone mapping. Cheap when nothing changed.
    pub(crate) fn sync(&mut self, files: &Arc<Vec<PathBuf>>, current: usize, tone: ToneOptions, cx: &mut Context<Self>) {
        if tone != self.tone {
            self.tone = tone;
            self.worker = None;
            for image in self.cache.clear() {
                cx.drop_image(image, None);
            }
        }
        // the view follows the current file, and otherwise stays where the user scrolled it
        if !Arc::ptr_eq(files, &self.files) || current != self.current {
            self.files = files.clone();
            self.current = current;
            self.scroll.scroll_to_item(current, ScrollStrategy::Center);
        }
    }

    /// The file at `path` was written: its thumbnail is made again.
    pub(crate) fn forget(&mut self, path: &Path, cx: &mut Context<Self>) {
        // a thumbnail being made now may still show the old file
        self.worker = None;
        for image in self.cache.remove(path) {
            cx.drop_image(image, None);
        }
        cx.notify();
    }

    /// Whether the thumbnail of `path` is ready (tests).
    pub fn has_thumbnail(&mut self, path: &Path) -> bool {
        self.cache.get(path).is_some()
    }

    /// Size in pixels of the thumbnail of `path`, if it is ready (tests).
    pub fn thumbnail_size(&mut self, path: &Path) -> Option<(u32, u32)> {
        self.cache.get(path).map(|image| {
            let size = image.size(0);
            (size.width.0 as u32, size.height.0 as u32)
        })
    }

    /// The next file to thumbnail: on screen first, then just beyond the edges.
    fn next_missing(&self) -> Option<PathBuf> {
        let end = self.visible.end.min(self.files.len());
        let start = self.visible.start.min(end);
        let ahead = end..(end + MARGIN).min(self.files.len());
        let behind = start.saturating_sub(MARGIN)..start;
        (start..end)
            .chain(ahead)
            .chain(behind)
            .map(|i| &self.files[i])
            .find(|path| !self.cache.contains(path))
            .cloned()
    }

    fn start_worker(&mut self, cx: &mut Context<Self>) {
        if self.worker.is_some() || self.next_missing().is_none() {
            return;
        }
        self.worker = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                // asked again every time, so what was scrolled away is never made
                let Ok(Some((path, decoders, tone))) = this.update(cx, |this, _| {
                    let next = this.next_missing();
                    if next.is_none() {
                        this.worker = None;
                    }
                    next.map(|path| (path, this.decoders.clone(), this.tone))
                }) else {
                    return;
                };
                let file = path.clone();
                let thumbnail = cx.background_spawn(async move { thumbnails::make(&decoders, &file, &tone) }).await;
                let bytes = thumbnail.as_ref().map_or(0, |t| t.bgra.len());
                let image = thumbnail.and_then(|t| {
                    let buffer = RgbaImage::from_raw(t.width, t.height, t.bgra)?;
                    Some(Arc::new(RenderImage::new([ImageFrame::new(buffer)])))
                });
                let stored = this.update(cx, |this, cx| {
                    for old in this.cache.insert(path, image, bytes) {
                        // frees the copy on the GPU as well
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                });
                if stored.is_err() {
                    return;
                }
            }
        }));
    }

    fn cell(&mut self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let path = self.files[index].clone();
        let selected = index == self.current;
        let name = SharedString::from(file_name(&path));
        let tip = name.clone();
        let picture = self.cache.get(&path).cloned();
        let shell = self.shell.clone();
        let mut frame = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(cx.theme().radius)
            .border_2()
            .border_color(if selected { cx.theme().primary } else { cx.theme().transparent });
        frame = match picture {
            Some(image) => frame.child(img(image).size_full().object_fit(ObjectFit::Contain)),
            // not made yet, or the file cannot be read
            None => frame.bg(cx.theme().muted),
        };
        let hover = cx.theme().accent;
        div()
            // file names are unique within a folder
            .id(SharedString::from(format!("thumbnail-{name}")))
            .test_support()
            .w(px(CELL))
            .h_full()
            .p_1()
            .rounded(cx.theme().radius)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(move |_, window, cx| {
                shell.update(cx, |shell, cx| shell.open_listed(path.clone(), window, cx)).ok();
            })
            .child(frame)
    }
}

impl Render for Filmstrip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sizes = Rc::new(vec![size(px(CELL), px(HEIGHT)); self.files.len()]);
        div()
            .id("filmstrip")
            .test_support()
            .flex_none()
            .w_full()
            .h(px(HEIGHT))
            .border_t_1()
            .border_color(cx.theme().border)
            // the list scrolls sideways only, and a mouse wheel turns up and down
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let delta = event.delta.pixel_delta(window.line_height());
                if delta.x.abs() >= delta.y.abs() {
                    return; // already sideways: the list has taken it
                }
                let handle = this.scroll.base_handle();
                let mut offset = handle.offset();
                offset.x = (offset.x + delta.y).clamp(-handle.max_offset().x, px(0.));
                handle.set_offset(offset);
                cx.notify();
            }))
            .child(
                h_virtual_list(cx.entity(), "filmstrip-list", sizes, |this, range: Range<usize>, _, cx| {
                    this.visible = range.clone();
                    this.start_worker(cx);
                    range.map(|i| this.cell(i, cx)).collect()
                })
                .track_scroll(&self.scroll),
            )
    }
}
