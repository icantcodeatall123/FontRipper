use std::path::PathBuf;

use fontripper_core::merge::merge_overlaps;
use kurbo::{BezPath, ParamCurveNearest, PathSeg, Point, Rect, Shape};

/// Points this close to an edge may land on either side of it after merging.
const EDGE: f64 = 0.75;

/// Compares inside and outside on a grid, and requires that no merged contours overlap.
fn assert_same_shape(before: &BezPath, after: &BezPath, about: &str) {
    let area = before.bounding_box().inflate(5.0, 5.0);
    for step in 0..900 {
        // Thirty by thirty, shifted by an odd fraction so that points rarely sit on the font's own grid.
        let (column, row) = (f64::from(step % 30) + 0.37, f64::from(step / 30) + 0.61);
        let point = Point::new(area.x0 + area.width() * column / 30.0, area.y0 + area.height() * row / 30.0);
        let (was, is) = (before.winding(point), after.winding(point));
        if (was != 0) != (is != 0) || is.abs() > 1 {
            let nearest = before.segments().map(|edge| edge.nearest(point, 1e-3).distance_sq).fold(f64::MAX, f64::min);
            assert!(nearest.sqrt() < EDGE, "{about}: {point:?} was {was} and is {is}");
        }
    }
}

#[test]
fn recorded_outlines_merge_like_skia() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/reference/overlaps.tsv");
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.lines().count() > 100);
    for (number, line) in text.lines().enumerate() {
        let [font, area, path] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("line {number}") };
        let about = format!("{font}, line {}", number + 1);
        let (expected, path) = (area.parse::<f64>().unwrap(), BezPath::from_svg(path).unwrap());
        let merged = merge_overlaps(&path).unwrap();
        assert!((merged.area() - expected).abs() < 1.0 + expected.abs() * 1e-4, "{about}: {}", merged.area());
        assert!(!merged.segments().any(|edge| matches!(edge, PathSeg::Cubic(_))), "{about}");
        assert_same_shape(&path, &merged, &about);
    }
}

#[test]
fn outer_edges_run_clockwise_and_counters_do_not() {
    let mut path = Rect::new(0.0, 0.0, 100.0, 100.0).to_path(0.1);
    path.extend(Rect::new(20.0, 20.0, 80.0, 80.0).to_path(0.1).reverse_subpaths());
    path.extend(Rect::new(90.0, 40.0, 150.0, 60.0).to_path(0.1));
    for path in [path.reverse_subpaths(), path] {
        let merged = merge_overlaps(&path).unwrap();
        let areas: Vec<f64> = merged.subpaths().map(|part| BezPath::from_vec(part.to_vec()).area()).collect();
        assert_eq!(areas.len(), 2);
        assert!(areas.iter().any(|&area| area < 0.0) && areas.contains(&3600.0), "{areas:?}");
        assert_eq!(merged.area(), -(10_000.0 - 3600.0 + 1000.0));
    }
}

#[test]
fn an_empty_outline_stays_empty() {
    assert!(merge_overlaps(&BezPath::new()).unwrap().is_empty());
}
