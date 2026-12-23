//! The embedded icons: the component library's set plus the toolbar's own, which that set lacks.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(ToolbarIcons, [Pencil, Trash, Printer, ExternalLink, Ellipsis, ChevronDown, Info, Plus, Minus, Scan, Maximize2, Minimize2, GalleryThumbnails, MonitorPlay, Pause, ArrowLeft, Columns2, RotateCcw, Undo2, Redo2, PenLine, Save, Crop, Sun, Wrench, Paintbrush, RotateCw, FlipHorizontal2, FlipVertical2, WandSparkles, Aperture, Contrast, SunDim, SunMedium, Moon, Palette, Pipette, Thermometer, Droplet, Gem, Blend, Eraser, CircleDot]);

/// The application's asset source.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ToolbarIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ToolbarIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName;

    #[test]
    fn every_toolbar_icon_is_embedded() {
        for icon in [IconName::Pencil, IconName::Trash, IconName::Printer, IconName::ExternalLink, IconName::Ellipsis, IconName::ChevronDown, IconName::Info, IconName::Plus, IconName::Minus, IconName::Scan, IconName::Maximize2, IconName::Minimize2, IconName::GalleryThumbnails, IconName::MonitorPlay, IconName::Pause, IconName::ArrowLeft, IconName::Columns2, IconName::RotateCcw, IconName::Undo2, IconName::Redo2, IconName::PenLine, IconName::Save, IconName::Crop, IconName::Sun, IconName::Wrench, IconName::Paintbrush, IconName::RotateCw, IconName::FlipHorizontal2, IconName::FlipVertical2, IconName::WandSparkles, IconName::Aperture, IconName::Contrast, IconName::SunDim, IconName::SunMedium, IconName::Moon, IconName::Palette, IconName::Pipette, IconName::Thermometer, IconName::Droplet, IconName::Gem, IconName::Blend, IconName::Eraser, IconName::CircleDot] {
            let path = gpui_kit::assets::IconNamed::path(icon);
            assert!(Assets.load(&path).unwrap().is_some(), "{path}");
        }
    }
}
