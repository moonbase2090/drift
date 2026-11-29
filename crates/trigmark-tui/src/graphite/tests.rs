use super::*;
use crate::DiffScreen;
use lunatui::App;
use lunatui_image::{ImageRequest, ImageSink, ImageSource, PixelSize, PixelTarget};
use lunatui_runtime::RenderMode;

#[derive(Default)]
struct Capture(Vec<(Rect, ImageSource)>);
impl ImageSink for Capture {
    fn supports_pixels(&self) -> bool {
        true
    }
    fn pixel_target(&self, rect: Rect) -> Option<PixelTarget> {
        Some(PixelTarget::new(
            PixelSize::new(u32::from(rect.width) * 10, u32::from(rect.height) * 20)?,
            true,
            None,
        ))
    }
    fn submit(&mut self, _: ImageRequest<'_>) -> bool {
        false
    }
    fn submit_raster(&mut self, source: &ImageSource, rect: Rect, _: i32) -> bool {
        self.0.push((rect, source.clone()));
        true
    }
}
impl Capture {
    fn at(&self, x: u16, y: u16) -> &ImageSource {
        &self
            .0
            .iter()
            .find(|(rect, _)| rect.x == x && rect.y == y)
            .unwrap()
            .1
    }
}

#[test]
fn changed_words_keep_their_own_tint_inside_rounded_hunk_rows() {
    let area = Rect::new(0, 0, 120, 36);
    let mut diff = DiffScreen::new(
        "alpha\nhello world\nomega\n",
        "alpha\nhello WORLD\nomega\n",
        "alpha\nhello world\nomega\n",
    );
    let mut grid = Grid::new(120, 36);
    let mut clusters = ClusterTable::new();
    diff.render(&mut grid, area, &mut clusters);
    let original = grid.clone();
    let glyphs = clusters.clone();
    let cells = Cells {
        grid: &original,
        clusters: &glyphs,
    };
    let theme = Theme::builtin(lunatui_theme::Variant::Dark);
    super::backdrop(&mut grid, area, &theme, theme.resolve(Token::Surface0));
    let mut capture = Capture::default();
    let mut cx = RenderCx::new(&mut grid, &mut clusters, &theme)
        .image_sink(&mut capture)
        .render_mode(RenderMode::Graphite);
    diff.render_graphite(area, &mut cx, &cells);
    let row = capture.at(0, 3);
    let rgb = |x: usize, y: usize| {
        let i = (row.size().width() as usize * y + x) * 4;
        &row.rgba8_pixels()[i..i + 3]
    };
    assert_ne!(rgb(0, 0), rgb(44, 3), "the hunk has an inset rounded tint");
    assert_ne!(
        rgb(44, 3),
        rgb(102, 3),
        "the changed word has a stronger tint"
    );
    assert_eq!(
        capture.at(59, 1).size().width(),
        10,
        "divider occupies its original cell"
    );
    assert_eq!(
        capture.at(0, 35).size().width(),
        1200,
        "footer spans the window"
    );
}

#[test]
fn the_accent_bar_follows_the_selected_tree_row() {
    use trigmark_core::{BaseProvenance, ScanEntry, ScanReport, Status};
    let report = ScanReport {
        package_version: "2.0".into(),
        reviewed_version: Some("1.0".into()),
        entries: vec![ScanEntry {
            path: ".config/example.conf".into(),
            template: None,
            status: Status::Conflict,
            badge: None,
            base: BaseProvenance::Reviewed,
            volatile: false,
            note: String::new(),
        }],
        backups: vec![],
        ignored: 0,
    };
    let theme = Theme::builtin(lunatui_theme::Variant::Dark);
    let Color::Rgb(r, g, b) = theme.resolve(Token::Accent) else {
        panic!("expected RGB accent")
    };
    let mut tree = crate::TreeScreen::new(&report);
    let area = Rect::new(0, 0, 120, 36);
    for expected in [3, 4] {
        let mut grid = Grid::new(120, 36);
        let mut clusters = ClusterTable::new();
        tree.render(&mut grid, area, &mut clusters);
        let original = grid.clone();
        let glyphs = clusters.clone();
        let cells = Cells {
            grid: &original,
            clusters: &glyphs,
        };
        super::backdrop(&mut grid, area, &theme, theme.resolve(Token::Surface0));
        let mut capture = Capture::default();
        let mut cx = RenderCx::new(&mut grid, &mut clusters, &theme)
            .image_sink(&mut capture)
            .render_mode(RenderMode::Graphite);
        tree.render_graphite(area, &mut cx, &cells);
        for y in [3, 4] {
            let img = capture.at(0, y);
            let offset = (10 * img.size().width() as usize + 2) * 4;
            assert_eq!(
                img.rgba8_pixels()[offset..offset + 3] == [r, g, b],
                y == expected
            );
        }
        tree.handle(&lunatui_term::Event::Key(lunatui_term::KeyEvent::press(
            lunatui_term::KeyCode::Down,
        )));
    }
}
