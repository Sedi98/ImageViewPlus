use crate::{Fit, MAX_ZOOM, MIN_ZOOM, OVERPAN, Point, Rect, Size, Viewport};

fn view(image: (f64, f64), area: (f64, f64), dpi: f64) -> Viewport {
    let mut view = Viewport::new();
    view.set_dpi(dpi);
    view.set_canvas(
        Size::new(area.0, area.1),
        Rect::new(0.0, 0.0, area.0, area.1),
    );
    view.set_image_size(Size::new(image.0, image.1));
    view.fit(Fit::Natural);
    view
}

fn near(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() <= tolerance, "{a} is not {b}");
}

#[test]
fn natural_and_contain() {
    let mut small = view((200.0, 100.0), (800.0, 600.0), 1.0);
    assert_eq!(small.factor(), 1.0);
    assert_eq!(small.target(), Rect::new(300.0, 250.0, 200.0, 100.0));
    small.fit(Fit::Contain);
    assert_eq!(small.factor(), 4.0);
    assert_eq!(small.target(), Rect::new(0.0, 100.0, 800.0, 400.0));

    let large = view((1600.0, 600.0), (800.0, 600.0), 1.0);
    assert_eq!(large.factor(), 0.5);
    assert_eq!(large.source(), Rect::new(0.0, 0.0, 1600.0, 600.0));
}

#[test]
fn a_fitted_picture_cannot_be_panned_or_overflow_the_area() {
    for width in 1..400 {
        let mut fitted = view((f64::from(width) * 7.0, 33.0), (641.0, 479.0), 1.25);
        fitted.fit(Fit::Contain);
        assert!(!fitted.pan_by(5.0, 5.0), "width {width}");
        assert!(fitted.target().right() <= 641.0);
        assert_eq!(fitted.source().width, f64::from(width) * 7.0);
    }
}

#[test]
fn resize_follows_the_fit_but_not_a_manual_zoom() {
    let mut picture = view((1600.0, 1200.0), (800.0, 600.0), 1.0);
    picture.set_canvas(Size::new(400.0, 300.0), Rect::new(0.0, 0.0, 400.0, 300.0));
    assert_eq!(picture.factor(), 0.25);

    assert!(picture.zoom_to(2.0, None));
    picture.set_canvas(Size::new(800.0, 600.0), Rect::new(0.0, 0.0, 800.0, 600.0));
    assert_eq!(picture.factor(), 2.0);
    let middle = picture.image_point(Point::new(400.0, 300.0)).unwrap();
    near(middle.x, 800.0, 1.0);
    near(middle.y, 600.0, 1.0);

    // A minimised window forgets nothing.
    picture.set_canvas(Size::default(), Rect::default());
    picture.set_canvas(Size::new(800.0, 600.0), Rect::new(0.0, 0.0, 800.0, 600.0));
    assert_eq!(picture.image_point(Point::new(400.0, 300.0)), Some(middle));
}

#[test]
fn choosing_the_fitted_factor_stops_following_the_window() {
    let mut picture = view((200.0, 100.0), (800.0, 600.0), 1.0);
    assert!(!picture.zoom_to(1.0, None));
    picture.set_canvas(Size::new(100.0, 100.0), Rect::new(0.0, 0.0, 100.0, 100.0));
    assert_eq!(picture.factor(), 1.0);
}

#[test]
fn fractional_dpi_draws_on_whole_device_pixels() {
    let mut picture = Viewport::new();
    picture.set_dpi(1.25);
    picture.set_canvas(Size::new(800.0, 600.0), Rect::new(3.0, 3.0, 794.0, 594.0));
    picture.set_image_size(Size::new(3001.0, 1999.0));
    picture.zoom_to(1.0, None);
    picture.pan_by(17.3, -4.1);
    let (source, target) = (picture.source(), picture.target());
    near(target.x * 1.25, (target.x * 1.25).round(), 1e-9);
    near(target.y * 1.25, (target.y * 1.25).round(), 1e-9);
    assert_eq!(source.x.fract(), 0.0);
    assert_eq!(source.y.fract(), 0.0);
    near(target.width * 1.25, source.width, 1e-9);
    assert!(target.x >= 3.0 && target.right() <= 797.0);
    assert!(source.right() <= 3001.0 && source.bottom() <= 1999.0);
}

#[test]
fn zoom_keeps_the_pixel_under_the_anchor() {
    let mut picture = view((4000.0, 3000.0), (800.0, 600.0), 1.25);
    picture.zoom_to(1.0, None);
    let anchor = Point::new(123.0, 456.0);
    let before = picture.image_point(anchor).unwrap();
    for factor in [1.7, 3.0, 8.0, 1.2] {
        assert!(picture.zoom_to(factor, Some(anchor)));
        let at = picture.canvas_point(before).unwrap();
        near(at.x * 1.25, anchor.x * 1.25, factor.max(1.0));
        near(at.y * 1.25, anchor.y * 1.25, factor.max(1.0));
    }
}

#[test]
fn an_anchor_off_the_canvas_means_the_centre() {
    let mut anchored = view((4000.0, 3000.0), (800.0, 600.0), 1.0);
    let mut centred = anchored.clone();
    anchored.zoom_to(2.0, Some(Point::new(-5.0, 900.0)));
    centred.zoom_to(2.0, None);
    assert_eq!(anchored.source(), centred.source());
}

#[test]
fn a_step_in_and_out_cancels() {
    let mut picture = view((4000.0, 3000.0), (800.0, 600.0), 1.0);
    picture.zoom_to(1.0, None);
    let source = picture.source();
    let at = Some(Point::new(200.0, 100.0));
    for _ in 0..7 {
        picture.zoom_by(1.2, at);
    }
    for _ in 0..7 {
        picture.zoom_by(1.0 / 1.2, at);
    }
    assert_eq!(picture.factor(), 1.0);
    near(picture.source().x, source.x, 1.0);
    near(picture.source().y, source.y, 1.0);
}

#[test]
fn manual_factors_are_clamped() {
    let mut picture = view((400.0, 300.0), (800.0, 600.0), 1.0);
    assert!(picture.zoom_to(1e9, None));
    assert_eq!(picture.factor(), MAX_ZOOM);
    assert!(!picture.zoom_by(2.0, None));
    assert!(picture.zoom_to(0.0, None));
    assert_eq!(picture.factor(), MIN_ZOOM);
    assert!(!picture.zoom_by(0.5, None));
}

#[test]
fn a_fit_outside_the_limits_does_not_jump() {
    let mut huge = view((1e6, 10.0), (800.0, 600.0), 1.0);
    let fitted = huge.factor();
    assert!(fitted < MIN_ZOOM);
    assert!(!huge.zoom_by(0.8, None));
    assert_eq!(huge.factor(), fitted);
    assert!(huge.zoom_by(1.2, None));
    near(huge.factor(), fitted * 1.2, 1e-12);

    let mut dot = view((1.0, 1.0), (800.0, 600.0), 1.0);
    dot.fit(Fit::Contain);
    assert!(!dot.zoom_by(1.2, None));
    assert_eq!(dot.factor(), 600.0);
}

#[test]
fn over_pan_stops_on_each_side() {
    let mut picture = view((2000.0, 1500.0), (800.0, 600.0), 1.0);
    picture.zoom_to(1.0, None);
    assert!(picture.pan_by(-1e308, -1e308));
    assert_eq!(
        picture.target(),
        Rect::new(OVERPAN, OVERPAN, 800.0 - OVERPAN, 600.0 - OVERPAN)
    );
    assert_eq!((picture.source().x, picture.source().y), (0.0, 0.0));
    assert!(!picture.pan_by(-1.0, -1.0));

    assert!(picture.pan_by(1e308, 1e308));
    assert_eq!(
        picture.target(),
        Rect::new(0.0, 0.0, 800.0 - OVERPAN, 600.0 - OVERPAN)
    );
    assert_eq!(picture.source().right(), 2000.0);
    assert_eq!(picture.source().bottom(), 1500.0);
    // Back from the limit at once, with nothing stored beyond it.
    assert!(picture.pan_by(-10.0, 0.0));
    assert_eq!(picture.source().right(), 2000.0 - (10.0 - OVERPAN).max(0.0));
}

#[test]
fn a_tiny_area_keeps_the_picture_in_view() {
    let mut picture = view((2000.0, 1500.0), (20.0, 20.0), 1.0);
    picture.zoom_to(1.0, None);
    picture.pan_by(-1e9, -1e9);
    assert_eq!(picture.target(), Rect::new(10.0, 10.0, 10.0, 10.0));
}

#[test]
fn image_and_canvas_points_round_trip() {
    let mut picture = view((4000.0, 3000.0), (800.0, 600.0), 1.25);
    picture.zoom_to(2.5, None);
    let point = Point::new(100.0, 200.0);
    let back = picture
        .canvas_point(picture.image_point(point).unwrap())
        .unwrap();
    near(back.x, point.x, 1e-9);
    near(back.y, point.y, 1e-9);

    let small = view((100.0, 100.0), (800.0, 600.0), 1.0);
    assert_eq!(small.image_point(Point::new(0.0, 0.0)), None);
    assert_eq!(
        small.image_point_unbounded(Point::new(0.0, 0.0)),
        Some(Point::new(-350.0, -250.0))
    );
}

#[test]
fn empty_input_shows_nothing_and_bad_input_is_ignored() {
    let mut empty = Viewport::default();
    assert_eq!(empty.source(), Rect::default());
    assert_eq!(empty.target(), Rect::default());
    assert_eq!(empty.image_point_unbounded(Point::default()), None);
    assert_eq!(empty.canvas_point(Point::default()), None);
    assert!(!empty.zoom_to(2.0, None));
    assert!(!empty.pan_by(1.0, 1.0));
    assert_eq!(empty.factor(), 1.0);

    let mut picture = view((4000.0, 3000.0), (800.0, 600.0), f64::NAN);
    assert_eq!(picture.dpi(), 1.0);
    let factor = picture.factor();
    assert!(!picture.zoom_to(f64::NAN, None));
    assert!(!picture.zoom_by(f64::INFINITY, None));
    assert!(!picture.zoom_to(2.0, Some(Point::new(f64::NAN, 0.0))));
    assert!(!picture.pan_by(f64::NAN, 0.0));
    assert_eq!(picture.factor(), factor);
}

#[test]
fn widest_images_do_not_overflow() {
    let width = f64::from(u32::MAX);
    let mut picture = view((width, width), (800.0, 600.0), 2.0);
    assert!(picture.target().right() <= 800.0);
    picture.zoom_to(MAX_ZOOM, None);
    picture.pan_by(1e300, 1e300);
    assert!(picture.source().right() <= width);
    assert!(picture.target().width > 0.0);
}
