//! The pages of a Typst document on screen: where each lies at a zoom, which are in sight and need a picture, and which
//! place of a page a click hits. Lengths are logical pixels unless they say otherwise.

use zap_protocol::document::PageInfo;

/// Around the pages and between them.
pub const GAP: f32 = 16.0;

/// Micrometers in a pixel of a page in its natural size, 96 to the inch.
const NATURAL: f32 = 25_400.0 / 96.0;

/// In a wide window a page grows to this much of its natural size and no further.
const LARGEST_FIT: f32 = 1.5;

/// The steps of the zoom; 1 fits the widest page.
const ZOOMS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0];

/// Pictures come in widths of whole steps, so that dragging a separator does not ask for one per pixel.
const STEP: i64 = 256;
/// The widest picture the server draws.
const WIDEST: i64 = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// The pages under each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheets {
    pub slots: Vec<Slot>,
    /// Of the area that scrolls.
    pub width: f32,
    pub height: f32,
    /// Pixels in a micrometer.
    scale: f32,
}

impl Sheets {
    pub fn new(pages: &[PageInfo], view_width: f32, zoom: f32) -> Sheets {
        let widest = pages.iter().map(|p| p.width_um).max().unwrap_or(0).max(1) as f32;
        let room = (view_width - 2.0 * GAP).max(50.0);
        let scale = (room / widest).min(LARGEST_FIT / NATURAL) * zoom;
        let mut top = GAP;
        let slots = pages.iter().map(|page| {
            let slot = Slot {
                top,
                width: page.width_um as f32 * scale,
                height: page.height_um as f32 * scale,
            };
            top += slot.height + GAP;
            slot
        });
        Sheets {
            slots: slots.collect(),
            width: view_width.max(widest * scale + 2.0 * GAP),
            height: top,
            scale,
        }
    }

    pub fn left(&self, slot: &Slot) -> f32 {
        (self.width - slot.width) / 2.0
    }

    /// Where the place at `x`, `y` of these pages is once they are laid out as `other`.
    pub fn moved(&self, x: f32, y: f32, other: &Sheets) -> (f32, f32) {
        let last = self.slots.len().saturating_sub(1);
        let index = self.slots.partition_point(|s| s.top + s.height < y).min(last);
        let (Some(from), Some(to)) = (self.slots.get(index), other.slots.get(index)) else {
            return (x, y);
        };
        let by = other.scale / self.scale;
        (
            other.left(to) + (x - self.left(from)) * by,
            to.top + (y - from.top) * by,
        )
    }

    /// The pages between `top` and `top + height`.
    pub fn in_sight(&self, top: f32, height: f32) -> std::ops::Range<usize> {
        let first = self.slots.partition_point(|s| s.top + s.height < top);
        let end = self.slots.partition_point(|s| s.top < top + height);
        first..end.max(first)
    }

    /// The page at a place of the scrolled area, with the place on it in micrometers.
    pub fn at(&self, x: f32, y: f32) -> Option<(usize, i64, i64)> {
        let index = self.slots.partition_point(|s| s.top + s.height < y);
        let slot = self.slots.get(index)?;
        let (x, y) = (x - self.left(slot), y - slot.top);
        let inside = (0.0..=slot.width).contains(&x) && (0.0..=slot.height).contains(&y);
        inside.then(|| (index, (x / self.scale) as i64, (y / self.scale) as i64))
    }
}

/// The width in device pixels to ask the picture of a page in.
pub fn picture_width(shown: f32, scale_factor: f32) -> i64 {
    let wanted = (shown * scale_factor).ceil() as i64;
    ((wanted + STEP - 1) / STEP * STEP).clamp(STEP, WIDEST)
}

/// Which of the pages in sight, and then of their neighbours, needs a picture: `has` gives the hash and width of the one
/// a page has.
pub fn next_picture(
    pages: &[PageInfo],
    in_sight: std::ops::Range<usize>,
    wanted: impl Fn(usize) -> i64,
    has: impl Fn(usize) -> Option<(String, i64)>,
) -> Option<usize> {
    let around = [Some(in_sight.end), in_sight.start.checked_sub(1)];
    in_sight.chain(around.into_iter().flatten()).find(|index| {
        let Some(page) = pages.get(*index) else {
            return false;
        };
        // A larger picture than needed is as good.
        !has(*index).is_some_and(|(hash, width)| hash == page.hash && width >= wanted(*index))
    })
}

/// The zoom `step` steps from `zoom`.
pub fn zoomed(zoom: f32, step: isize) -> f32 {
    let at = ZOOMS.iter().position(|z| *z >= zoom).unwrap_or(ZOOMS.len() - 1);
    let next = at.saturating_add_signed(step).min(ZOOMS.len() - 1);
    ZOOMS.get(next).copied().unwrap_or(1.0)
}

/// The name of the PDF of the document at `path`.
pub fn pdf_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    format!("{}.pdf", name.strip_suffix(".typ").unwrap_or(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(width_um: i64, height_um: i64, hash: &str) -> PageInfo {
        PageInfo {
            width_um,
            height_um,
            hash: hash.to_owned(),
        }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    fn two() -> Vec<PageInfo> {
        vec![page(210_000, 297_000, "a"), page(297_000, 210_000, "b")]
    }

    #[test]
    fn the_widest_page_fits_and_the_others_keep_their_scale() {
        let sheets = Sheets::new(&two(), 632.0, 1.0);
        let [portrait, landscape] = sheets.slots.as_slice() else {
            panic!("{sheets:?}")
        };
        assert!((landscape.width - 600.0).abs() < 0.1);
        assert!((portrait.height - 600.0).abs() < 0.1);
        assert!((landscape.top - (portrait.height + 2.0 * GAP)).abs() < 0.1);
        assert!(near(sheets.width, 632.0));
        // Wider than the window, the area scrolls sideways too.
        assert!(Sheets::new(&two(), 632.0, 2.0).width > 1200.0);
        // A wide window does not blow a page up.
        let wide = Sheets::new(&two(), 5000.0, 1.0);
        assert!(wide.slots.iter().all(|s| s.width < 1700.0));
    }

    #[test]
    fn a_click_names_the_page_and_the_place_on_it() {
        let sheets = Sheets::new(&two(), 632.0, 1.0);
        let slot = sheets.slots[1];
        let hit = sheets.at(GAP + slot.width / 2.0, slot.top + slot.height / 2.0);
        let Some((1, x, y)) = hit else { panic!("{hit:?}") };
        assert!((x - 148_500).abs() < 200 && (y - 105_000).abs() < 200, "{x} {y}");
        // Beside a page and between two there is nothing.
        assert_eq!(sheets.at(2.0, slot.top + 5.0), None);
        assert_eq!(sheets.at(300.0, slot.top - 3.0), None);
        assert_eq!(sheets.at(300.0, sheets.height + 9.0), None);
    }

    #[test]
    fn a_place_stays_on_its_page_when_the_pages_change_size() {
        let (one, two) = (Sheets::new(&two(), 632.0, 1.0), Sheets::new(&two(), 932.0, 2.0));
        for (x, y) in [(300.0, 200.0), (200.0, 900.0)] {
            let (at, there) = (one.at(x, y), one.moved(x, y, &two));
            let found = two.at(there.0, there.1);
            let (Some((page, a, b)), Some((same, c, d))) = (at, found) else {
                panic!("{at:?} {found:?}")
            };
            assert!(
                page == same && (a - c).abs() < 300 && (b - d).abs() < 300,
                "{at:?} {found:?}"
            );
        }
        let (x, y) = Sheets::default().moved(1.0, 2.0, &two);
        assert!(near(x, 1.0) && near(y, 2.0));
    }

    #[test]
    fn pages_in_sight_get_their_pictures_first() {
        let pages: Vec<PageInfo> = ["a", "b", "c", "d"].map(|h| page(210_000, 297_000, h)).into();
        let sheets = Sheets::new(&pages, 632.0, 1.0);
        let second = sheets.slots[1];
        let sight = sheets.in_sight(second.top + 10.0, 100.0);
        assert_eq!(sight, 1..2);
        assert_eq!(sheets.in_sight(second.top - 100.0, 200.0), 0..2);
        let next =
            |has: &dyn Fn(usize) -> Option<(String, i64)>| next_picture(&pages, sight.clone(), |_| 512, has);
        let named = |i: usize| pages[i].hash.clone();
        assert_eq!(next(&|_| None), Some(1));
        assert_eq!(next(&|i| (i == 1).then(|| (named(i), 512))), Some(2));
        assert_eq!(next(&|i| (i != 0).then(|| (named(i), 512))), Some(0));
        assert_eq!(next(&|i| Some((named(i), 1024))), None);
        // Too small, or of the page as it was.
        assert_eq!(next(&|i| Some((named(i), 256))), Some(1));
        assert_eq!(next(&|_| Some(("old".to_owned(), 512))), Some(1));
    }

    #[test]
    fn pictures_have_whole_steps_and_a_limit() {
        assert_eq!(picture_width(600.0, 1.0), 768);
        assert_eq!(picture_width(600.0, 2.0), 1280);
        assert_eq!(picture_width(9000.0, 2.0), 4096);
        assert_eq!(picture_width(0.0, 1.0), 256);
    }

    #[test]
    fn zoom_goes_by_steps_and_stops_at_the_ends() {
        {
            for (from, step, to) in [(1.0, 1, 1.5), (1.0, -1, 0.75), (6.0, 1, 6.0), (0.25, -1, 0.25)] {
                assert!(near(zoomed(from, step), to), "{from} {step}");
            }
        }
    }

    #[test]
    fn the_pdf_is_named_like_the_document() {
        assert_eq!(pdf_name("docs/review-Proto.typ"), "review-Proto.pdf");
    }
}
