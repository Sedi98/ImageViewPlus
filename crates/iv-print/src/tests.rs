use serde_json::json;

use crate::plan::plan_on;
use crate::*;

const WIDE_PICTURE: (u32, u32) = (3000, 2000);
const TALL_PICTURE: (u32, u32) = (2000, 3000);

fn with(layout: Layout) -> PrintSettings {
    PrintSettings { layout, ..Default::default() }
}

fn lying(p: &Plan) -> bool {
    p.page.0 > p.page.1
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

#[test]
fn full_page_is_one_print_inside_the_margins_following_the_picture() {
    let p = plan(&with(Layout::Full), WIDE_PICTURE).unwrap();
    assert!(lying(&p) && p.sheets.len() == 1 && p.sheets[0].cells.len() == 1);
    let c = p.sheets[0].cells[0];
    let margin = Margins::Normal.width();
    assert!(c.clip.x >= margin - 0.05 && c.clip.x + c.clip.w <= p.page.0 - margin + 0.05);
    assert!(close(c.clip.x + c.clip.w / 2.0, p.page.0 / 2.0) && close(c.clip.y + c.clip.h / 2.0, p.page.1 / 2.0));
    assert!(!c.turned && c.name_band.is_none());
    assert!(!lying(&plan(&with(Layout::Full), TALL_PICTURE).unwrap()));
}

#[test]
fn margins_grow_from_nothing_to_more_than_an_inch() {
    let widths: Vec<f32> = Margins::ALL.iter().map(|m| m.width()).collect();
    assert!(widths[0] == 0.0 && widths.windows(2).all(|w| w[0] < w[1]));
    assert!(widths[2] <= 72.0 && widths[3] > 72.0);
}

#[test]
fn fit_fill_and_actual_size() {
    let settings = PrintSettings { margins: Margins::None, orientation: Orientation::Portrait, auto_turn: false, ..Default::default() };
    let (pw, ph) = Paper::A4.size();
    let fit = plan(&settings, WIDE_PICTURE).unwrap().sheets[0].cells[0];
    assert!(close(fit.picture.w, pw) && fit.picture.h < ph && close(fit.clip.w, fit.picture.w) && close(fit.clip.h, fit.picture.h));
    let fill = plan(&PrintSettings { scaling: Scaling::Fill, ..settings.clone() }, WIDE_PICTURE).unwrap().sheets[0].cells[0];
    assert!(close(fill.picture.h, ph) && fill.picture.w > pw && close(fill.clip.w, pw));
    let actual = plan(&PrintSettings { scaling: Scaling::ActualSize, ..settings }, (96, 192)).unwrap().sheets[0].cells[0];
    assert!(close(actual.picture.w, 72.0) && close(actual.picture.h, 144.0));
}

#[test]
fn the_picture_is_turned_to_the_cell_unless_told_not_to_or_square() {
    let settings = PrintSettings { orientation: Orientation::Portrait, ..Default::default() };
    assert!(plan(&settings, WIDE_PICTURE).unwrap().sheets[0].cells[0].turned);
    assert!(!plan(&settings, TALL_PICTURE).unwrap().sheets[0].cells[0].turned);
    assert!(!plan(&settings, (100, 100)).unwrap().sheets[0].cells[0].turned);
    let still = PrintSettings { auto_turn: false, ..settings };
    assert!(!plan(&still, WIDE_PICTURE).unwrap().sheets[0].cells[0].turned);
}

#[test]
fn n_per_page_gives_equal_cells_that_do_not_touch() {
    for (layout, n) in [(Layout::Two, 2), (Layout::Four, 4), (Layout::Six, 6), (Layout::Nine, 9)] {
        let p = plan(&PrintSettings { copies: n, scaling: Scaling::Fill, ..with(layout) }, WIDE_PICTURE).unwrap();
        assert_eq!(p.sheets.len(), 1, "{layout:?}");
        let cells = &p.sheets[0].cells;
        assert_eq!(cells.len(), n as usize);
        for (i, a) in cells.iter().enumerate() {
            assert!(close(a.clip.w, cells[0].clip.w) && close(a.clip.h, cells[0].clip.h));
            for b in &cells[i + 1..] {
                let apart = a.clip.x + a.clip.w < b.clip.x + 0.01 || b.clip.x + b.clip.w < a.clip.x + 0.01
                    || a.clip.y + a.clip.h < b.clip.y + 0.01 || b.clip.y + b.clip.h < a.clip.y + 0.01;
                assert!(apart, "{layout:?}: {a:?} {b:?}");
            }
        }
    }
    // two wide pictures go one above the other on an upright sheet, filling its width
    let p = plan(&PrintSettings { copies: 2, auto_turn: false, ..with(Layout::Two) }, WIDE_PICTURE).unwrap();
    assert!(!lying(&p));
    assert!(p.sheets[0].cells[1].clip.y > p.sheets[0].cells[0].clip.y + 100.0);
}

#[test]
fn fixed_sizes_are_true_size_centred_and_as_many_as_fit() {
    let p = plan(&PrintSettings { copies: 2, ..with(Layout::Photo10x15) }, WIDE_PICTURE).unwrap();
    assert_eq!(p.sheets.len(), 1);
    let cells = &p.sheets[0].cells;
    assert_eq!(cells.len(), 2);
    let (long, short) = (150.0 * 72.0 / 25.4, 100.0 * 72.0 / 25.4);
    // a 3:2 picture fills a 15 x 10 print exactly
    assert!(close(cells[0].clip.w, long) && close(cells[0].clip.h, short), "{:?}", cells[0].clip);
    let top = cells[0].clip.y;
    let bottom = cells[1].clip.y + cells[1].clip.h;
    assert!(close(top, p.page.1 - bottom), "block centred");

    let wallets = plan(&PrintSettings { fill_sheet: true, ..with(Layout::Wallet) }, TALL_PICTURE).unwrap();
    // lying prints: two by four beats upright two by three
    assert_eq!(wallets.sheets[0].cells.len(), 8);
    assert!(plan(&PrintSettings { fill_sheet: true, ..with(Layout::Passport) }, TALL_PICTURE).unwrap().sheets[0].cells.len() >= 25);
}

#[test]
fn a_fixed_size_too_large_for_the_paper_is_shrunk_keeping_its_shape() {
    let settings = PrintSettings { paper: Paper::A5, fill_sheet: true, scaling: Scaling::Fill, ..with(Layout::Photo20x25) };
    let p = plan(&settings, TALL_PICTURE).unwrap();
    let cells = &p.sheets[0].cells;
    assert_eq!(cells.len(), 1);
    assert!(close(cells[0].clip.w / cells[0].clip.h, 0.8), "{:?}", cells[0].clip);
    assert!(cells[0].clip.w <= p.page.0 && cells[0].clip.h <= p.page.1);
}

#[test]
fn contact_sheet_has_names_and_more_prints_along_the_longer_side() {
    for orientation in [Orientation::Portrait, Orientation::Landscape] {
        let settings = PrintSettings { copies: 24, orientation, ..with(Layout::ContactSheet) };
        let p = plan(&settings, WIDE_PICTURE).unwrap();
        let cells = &p.sheets[0].cells;
        assert!(cells.len() >= 20);
        assert!(cells.iter().all(|c| c.name_band.is_some()), "names are forced");
        let columns = cells.iter().filter(|c| close(c.clip.y, cells[0].clip.y)).count();
        assert_eq!(columns > cells.len() / columns, lying(&p));
    }
}

#[test]
fn a_name_sits_under_its_picture_and_low_cells_have_none() {
    let settings = PrintSettings { file_names: true, ..Default::default() };
    let c = plan(&settings, TALL_PICTURE).unwrap().sheets[0].cells[0];
    let band = c.name_band.unwrap();
    assert!(band.y >= c.clip.y + c.clip.h - 0.05);
    let low = plan_on((200.0, 30.0), &PrintSettings { margins: Margins::None, orientation: Orientation::Landscape, ..settings }, TALL_PICTURE).unwrap();
    assert!(low.sheets[0].cells[0].name_band.is_none());
}

#[test]
fn copies_fill_cells_then_sheets_and_round_up_when_filling() {
    let count = |p: &Plan| p.sheets.iter().map(|s| s.cells.len()).collect::<Vec<_>>();
    let settings = PrintSettings { copies: 6, ..with(Layout::Four) };
    assert_eq!(count(&plan(&settings, WIDE_PICTURE).unwrap()), [4, 2]);
    assert_eq!(count(&plan(&PrintSettings { fill_sheet: true, ..settings }, WIDE_PICTURE).unwrap()), [4, 4]);
    assert_eq!(count(&plan(&PrintSettings { copies: 3, ..Default::default() }, WIDE_PICTURE).unwrap()), [1, 1, 1]);
}

#[test]
fn page_ranges() {
    let sheets = |text: &str| plan(&PrintSettings { copies: 5, sheets: text.into(), ..Default::default() }, WIDE_PICTURE).map(|p| p.sheets.len());
    for (text, n) in [("", 5), ("  ", 5), ("3", 1), ("1-3", 3), ("-2", 2), ("4-", 2), ("1, 3; 5", 3), ("1 1 1-2", 2), ("4-99999999999999999999999", 2)] {
        assert_eq!(sheets(text), Ok(n), "{text:?}");
    }
    for text in ["0", "3-1", "6", "6-", "a", "1-2-3", "-", "+1", "1.5", "99999999999999999999999"] {
        assert_eq!(sheets(text), Err(PlanError::Range(5)), "{text:?}");
    }
    assert_eq!(PlanError::Range(5).to_string(), "the page range selects none of the 5 sheets");
}

#[test]
fn no_room_is_an_error_and_odd_paper_never_panics() {
    let wide = PrintSettings { margins: Margins::Wide, ..Default::default() };
    assert_eq!(plan_on((100.0, 100.0), &wide, WIDE_PICTURE), Err(PlanError::NothingToPrint));
    assert_eq!(plan(&wide, (0, 5)), Err(PlanError::NothingToPrint));
    for &layout in Layout::ALL {
        for paper in [(0.0, 0.0), (1.0, 1.0), (3.0, 500.0), (1.0e7, 1.0e7), (f32::NAN, 100.0), (f32::INFINITY, 100.0)] {
            for margins in [Margins::None, Margins::Wide] {
                let settings = PrintSettings { margins, fill_sheet: false, file_names: true, ..with(layout) };
                let _ = plan_on(paper, &settings, (1, 100_000));
            }
        }
    }
}

#[test]
fn settings_survive_json_and_bad_entries_keep_their_defaults() {
    let settings = PrintSettings {
        printer: Some("A \"b\"".into()),
        paper: Paper::Photo4x6,
        layout: Layout::Passport,
        scaling: Scaling::ActualSize,
        orientation: Orientation::Landscape,
        margins: Margins::None,
        copies: 999,
        sheets: "2-".into(),
        fill_sheet: true,
        grayscale: true,
        auto_turn: false,
        file_names: true,
    };
    assert_eq!(PrintSettings::from_json(&settings.to_json()), settings);
    assert_eq!(PrintSettings::from_json(&PrintSettings::default().to_json()), PrintSettings::default());
    for garbage in [json!(null), json!(3), json!([1]), json!("x"), json!({"copies": 0, "paper": "B9", "layout": 4, "grayscale": "yes", "printer": ""})] {
        assert_eq!(PrintSettings::from_json(&garbage), PrintSettings::default(), "{garbage}");
    }
    let partly = PrintSettings::from_json(&json!({"copies": 1000, "layout": "grid-9"}));
    assert_eq!((partly.copies, partly.layout), (1, Layout::Nine));
}
