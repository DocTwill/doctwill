//! How wide the letters of the two fonts are that old metafiles name most. Their records often do
//! not store it.

/// The average width, as Windows counts it to stretch a font that is asked for a width, and the
/// widths of the letters from the space to the tilde, rounded up; in thousandths of the size of
/// the font.
pub(super) struct Widths(f32, [u16; 95]);

impl Widths {
    /// Of a font by the name that Windows knows it by.
    pub(super) fn of(name: &str, bold: bool, italic: bool) -> Option<&'static Self> {
        let is = |names: [&str; 2]| names.iter().any(|n| name.trim().eq_ignore_ascii_case(n));
        // Italic letters of Arial are as wide as the upright ones; those of Times are not.
        match bold {
            false if is(["Arial", "Helvetica"]) => Some(&ARIAL),
            true if is(["Arial", "Helvetica"]) => Some(&ARIAL_BOLD),
            false if is(["Times New Roman", "Times"]) && !italic => Some(&TIMES),
            true if is(["Times New Roman", "Times"]) && !italic => Some(&TIMES_BOLD),
            _ => None,
        }
    }
    /// How long these letters are at a size, in a font that is asked for this average width, or
    /// for none. `None` when the table does not have all of them.
    pub(super) fn length(&self, letters: &str, size: f32, width: f32) -> Option<f32> {
        let of = |c: char| self.1.get((c as usize).checked_sub(32)?).copied();
        let natural: u32 = (letters.chars())
            .map(|c| of(c).map(u32::from))
            .sum::<Option<u32>>()?;
        let scale = if width == 0. {
            size / 1000.
        } else {
            width / self.0
        };
        Some(natural as f32 * scale)
    }
}

static ARIAL: Widths = Widths(
    441.,
    [
        278, 278, 355, 557, 557, 890, 667, 191, 334, 334, 390, 584, 278, 334, 278, 278, 557, 557,
        557, 557, 557, 557, 557, 557, 557, 557, 278, 278, 584, 584, 584, 557, 1016, 667, 667, 723,
        723, 667, 611, 778, 723, 278, 500, 667, 557, 834, 723, 778, 667, 778, 723, 667, 611, 723,
        667, 944, 667, 667, 611, 278, 278, 278, 470, 557, 334, 557, 557, 500, 557, 557, 278, 557,
        557, 223, 223, 500, 223, 834, 557, 557, 557, 557, 334, 500, 278, 557, 500, 723, 500, 500,
        500, 334, 260, 334, 584,
    ],
);

static ARIAL_BOLD: Widths = Widths(
    479.,
    [
        278, 334, 475, 557, 557, 890, 723, 238, 334, 334, 390, 584, 278, 334, 278, 278, 557, 557,
        557, 557, 557, 557, 557, 557, 557, 557, 334, 334, 584, 584, 584, 611, 976, 723, 723, 723,
        723, 667, 611, 778, 723, 278, 557, 723, 611, 834, 723, 778, 667, 778, 723, 667, 611, 723,
        667, 944, 667, 667, 611, 334, 278, 334, 584, 557, 334, 557, 611, 557, 611, 557, 334, 611,
        611, 278, 278, 557, 278, 890, 611, 611, 611, 611, 390, 557, 334, 611, 557, 778, 557, 557,
        500, 390, 280, 390, 584,
    ],
);

static TIMES: Widths = Widths(
    400.,
    [
        250, 334, 409, 500, 500, 834, 778, 181, 334, 334, 500, 564, 250, 334, 250, 278, 500, 500,
        500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 723, 667, 667,
        723, 611, 557, 723, 723, 334, 390, 723, 611, 890, 723, 723, 557, 723, 667, 557, 611, 723,
        723, 944, 723, 723, 611, 334, 278, 334, 470, 500, 334, 444, 500, 444, 500, 444, 334, 500,
        500, 278, 278, 500, 278, 778, 500, 500, 500, 500, 334, 390, 278, 500, 500, 723, 500, 500,
        444, 480, 201, 480, 542,
    ],
);

static TIMES_BOLD: Widths = Widths(
    426.,
    [
        250, 334, 556, 500, 500, 1000, 834, 278, 334, 334, 500, 570, 250, 334, 250, 278, 500, 500,
        500, 500, 500, 500, 500, 500, 500, 500, 334, 334, 570, 570, 570, 500, 931, 723, 667, 723,
        723, 667, 611, 778, 778, 390, 500, 778, 667, 944, 723, 778, 611, 778, 723, 557, 667, 723,
        723, 1000, 723, 723, 667, 334, 278, 334, 582, 500, 334, 500, 557, 444, 557, 444, 334, 500,
        557, 278, 334, 557, 278, 834, 557, 500, 557, 557, 444, 390, 334, 557, 500, 723, 500, 500,
        444, 395, 221, 395, 521,
    ],
);
