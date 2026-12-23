//! What is seen where paints lie over each other (ISO 32000-1, 11.3).
//!
//! The drawing does not tell every colour: a picture has any, and a dashed line
//! may leave a place free. So a place has a range of colours, and a text is only
//! hidden where it shows on none of them.
use super::{Colour, Ink, SAME, WHITE};
use crate::object::Object;

/// How a paint is mixed with what lies under it (11.3.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    /// Of a group that is mixed as a whole.
    Unknown,
}

impl Blend {
    /// The first mode of a list that viewers know. They take no other for one.
    pub fn of(modes: &Object) -> Self {
        let list = modes.as_array().map_or(&[][..], |modes| &modes[..]);
        let mut names = std::iter::once(modes)
            .chain(list)
            .filter_map(Object::as_name);
        names.find_map(Self::named).unwrap_or_default()
    }

    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "Normal" | "Compatible" => Self::Normal,
            "Multiply" => Self::Multiply,
            "Screen" => Self::Screen,
            "Overlay" => Self::Overlay,
            "Darken" => Self::Darken,
            "Lighten" => Self::Lighten,
            "ColorDodge" => Self::ColorDodge,
            "ColorBurn" => Self::ColorBurn,
            "HardLight" => Self::HardLight,
            "SoftLight" => Self::SoftLight,
            "Difference" => Self::Difference,
            "Exclusion" => Self::Exclusion,
            "Hue" => Self::Hue,
            "Saturation" => Self::Saturation,
            "Color" => Self::Color,
            "Luminosity" => Self::Luminosity,
            _ => return None,
        })
    }

    /// Whether it needs all parts of a colour at once (11.3.5.3).
    fn is_whole(self) -> bool {
        use Blend::{Color, Hue, Luminosity, Saturation};
        matches!(self, Hue | Saturation | Color | Luminosity)
    }

    /// What a colour makes of the one below.
    fn mix(self, under: Colour, own: Colour) -> Colour {
        match self {
            Self::Hue => with_light(with_strength(own, strength(under)), light(under)),
            Self::Saturation => with_light(with_strength(under, strength(own)), light(under)),
            Self::Color => with_light(own, light(under)),
            Self::Luminosity => with_light(under, light(own)),
            _ => [0, 1, 2].map(|i| self.part(under[i], own[i])),
        }
    }

    /// The same for red, green or blue (11.3.5.2).
    fn part(self, under: f32, own: f32) -> f32 {
        let hard = |under: f32, own: f32| match own <= 0.5 {
            true => 2.0 * under * own,
            false => 1.0 - 2.0 * (1.0 - under) * (1.0 - own),
        };
        match self {
            Self::Multiply => under * own,
            Self::Screen => under + own - under * own,
            Self::Overlay => hard(own, under),
            Self::Darken => under.min(own),
            Self::Lighten => under.max(own),
            // Full light and none are painted as they are by most viewers.
            Self::ColorDodge if own >= 1.0 => 1.0,
            Self::ColorDodge => (under / (1.0 - own)).min(1.0),
            Self::ColorBurn if own <= 0.0 => 0.0,
            Self::ColorBurn => 1.0 - ((1.0 - under) / own).min(1.0),
            Self::HardLight => hard(under, own),
            Self::SoftLight if own <= 0.5 => under - (1.0 - 2.0 * own) * under * (1.0 - under),
            Self::SoftLight => {
                let root = match under <= 0.25 {
                    true => ((16.0 * under - 12.0) * under + 4.0) * under,
                    false => under.sqrt(),
                };
                under + (2.0 * own - 1.0) * (root - under)
            }
            Self::Difference => (under - own).abs(),
            Self::Exclusion => under + own - 2.0 * under * own,
            _ => own,
        }
    }
}

fn light([r, g, b]: Colour) -> f32 {
    0.3 * r + 0.59 * g + 0.11 * b
}

fn strength([r, g, b]: Colour) -> f32 {
    r.max(g).max(b) - r.min(g).min(b)
}

fn with_light(colour: Colour, wanted: f32) -> Colour {
    let more = wanted - light(colour);
    let new = colour.map(|part| part + more);
    let [r, g, b] = new;
    let (least, most) = (r.min(g).min(b), r.max(g).max(b));
    new.map(|part| {
        if least < 0.0 {
            wanted + (part - wanted) * wanted / (wanted - least)
        } else if most > 1.0 {
            wanted + (part - wanted) * (1.0 - wanted) / (most - wanted)
        } else {
            part
        }
    })
}

fn with_strength(colour: Colour, wanted: f32) -> Colour {
    let [r, g, b] = colour;
    let (least, own) = (r.min(g).min(b), strength(colour));
    colour.map(|part| match own > 0.0 {
        true => (part - least) * wanted / own,
        false => 0.0,
    })
}

/// What a paint does to its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mark {
    pub ink: Ink,
    /// Its opacity.
    pub alpha: f32,
    pub blend: Blend,
    /// Whether some of it may be missing, as of a dashed line or of what is
    /// painted through a soft mask.
    pub partly: bool,
    /// Whether it is painted in a group. Some viewers mix it only with what the
    /// group has painted before it.
    pub apart: bool,
}

impl Mark {
    /// The same without a colour that the drawing tells.
    pub fn unknown(self) -> Self {
        Self {
            ink: Ink::Unknown,
            ..self
        }
    }

    pub fn paints(&self) -> bool {
        self.ink != Ink::Nothing && self.alpha > 0.0
    }

    /// Whether the drawing tells what it makes of its place.
    pub fn is_told(&self) -> bool {
        matches!(self.ink, Ink::Colour(_)) && self.blend != Blend::Unknown
    }

    /// Whether it is mixed with what lies under it in a way of its own.
    pub fn is_mixed(&self) -> bool {
        self.blend != Blend::Normal || self.partly
    }

    /// What a place under it has in the end, if nothing shows through.
    pub fn alone(&self) -> Option<Shade> {
        let shade = match self.ink {
            Ink::Colour(colour) => Shade::of(colour),
            Ink::Dots(_) | Ink::Unknown => Shade::ANY,
            Ink::Nothing => return None,
        };
        (self.alpha > 0.99 && !self.is_mixed()).then_some(shade)
    }

    /// The same, if it is a colour that the drawing tells.
    pub fn colour(&self) -> Option<Colour> {
        match self.ink {
            Ink::Colour(colour) => self.alone().map(|_| colour),
            _ => None,
        }
    }

    /// How much of the difference between two colours under it is left at most.
    pub fn through(&self) -> f32 {
        if self.partly {
            return 1.0;
        }
        let part = |own: f32| match self.blend {
            Blend::Normal => 0.0,
            Blend::Multiply => own,
            Blend::Screen => 1.0 - own,
            Blend::HardLight => 2.0 * own.min(1.0 - own),
            Blend::Darken if own <= SAME => 0.0,
            Blend::Lighten if own >= 1.0 - SAME => 0.0,
            Blend::Exclusion => (1.0 - 2.0 * own).abs(),
            // The others can make a difference larger, too.
            _ => 1.0,
        };
        let left = match (self.ink, self.blend) {
            (Ink::Colour(own), _) => own.map(part).into_iter().fold(0.0, f32::max),
            (Ink::Unknown, Blend::Normal) => 0.0,
            _ => 1.0,
        };
        1.0 - self.alpha + self.alpha * left
    }
}

/// The colours that a place may have: the least and the most red, green and blue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shade {
    low: Colour,
    high: Colour,
    /// Whether the paper can be seen. For some viewers it is white, for others it
    /// is nothing that a paint could be mixed with.
    bare: bool,
}

impl Shade {
    pub const PAPER: Self = Self {
        low: WHITE,
        high: WHITE,
        bare: true,
    };
    const ANY: Self = Self {
        low: [0.0; 3],
        high: [1.0; 3],
        bare: false,
    };

    pub fn of(colour: Colour) -> Self {
        Self {
            low: colour,
            high: colour,
            bare: false,
        }
    }

    /// All colours of both.
    pub fn join(self, other: Self) -> Self {
        Self {
            low: [0, 1, 2].map(|i| self.low[i].min(other.low[i])),
            high: [0, 1, 2].map(|i| self.high[i].max(other.high[i])),
            bare: self.bare || other.bare,
        }
    }

    /// Some of its colours: the only one, or the ends and what lies between them.
    fn some(&self) -> impl Iterator<Item = Colour> + '_ {
        let count = if self.low == self.high { 1 } else { 5 };
        (0..count).map(|step| {
            let at = step as f32 / 4.0;
            [0, 1, 2].map(|i| self.low[i] + (self.high[i] - self.low[i]) * at)
        })
    }

    /// What it is after something is painted over it.
    pub fn under(self, mark: &Mark) -> Self {
        let painted = match (mark.ink, mark.blend) {
            (Ink::Nothing, _) => return self,
            (Ink::Colour(own), Blend::Normal) => Self::of(own),
            (Ink::Colour(own), blend) if self.is_told(blend) => {
                let mixed = self.some().map(|under| Self::of(blend.mix(under, own)));
                let mixed = mixed.reduce(Self::join).unwrap_or(Self::ANY);
                // Between two colours lies the one that a difference makes black.
                match blend {
                    Blend::Difference if self.low != self.high => Self {
                        low: [0.0; 3],
                        ..mixed
                    },
                    _ if self.bare || mark.apart => mixed.join(Self::of(own)),
                    _ => mixed,
                }
            }
            _ => Self::ANY,
        };
        let part = |a: Colour, b: Colour| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * mark.alpha);
        let new = Self {
            low: part(self.low, painted.low),
            high: part(self.high, painted.high),
            bare: self.bare && mark.alpha <= 0.99,
        };
        match mark.partly {
            true => new.join(self),
            false => new,
        }
    }

    /// Whether the colours that a mode makes of it are known.
    fn is_told(&self, blend: Blend) -> bool {
        blend != Blend::Unknown && !(blend.is_whole() && self.low != self.high)
    }

    /// Whether what is painted over it can be told from it.
    pub fn shows(&self, mark: &Mark) -> bool {
        self.contrast(mark) > SAME
    }

    /// The most light that it may have.
    pub fn light(&self) -> f32 {
        light(self.high)
    }

    /// How far what is painted over it may be from it in red, green or blue.
    pub fn contrast(&self, mark: &Mark) -> f32 {
        let far = |own: Colour, under: Colour| {
            let apart = (0..3).map(|i| (own[i] - under[i]).abs());
            apart.fold(0.0, f32::max)
        };
        let alone = |own| far(own, self.low).max(far(own, self.high));
        let most = match (mark.ink, mark.blend) {
            (Ink::Nothing, _) => 0.0,
            (Ink::Colour(own), Blend::Normal) => alone(own),
            (Ink::Colour(own), blend) if self.is_told(blend) => {
                let mixed = self.some().map(|under| far(blend.mix(under, own), under));
                let mixed = mixed.fold(0.0, f32::max);
                match self.bare || mark.apart {
                    true => mixed.max(alone(own)),
                    false => mixed,
                }
            }
            _ => 1.0,
        };
        most * mark.alpha
    }

    /// Whether a colour is farther from it than some step.
    pub fn is_far(&self, own: Colour, step: f32) -> bool {
        let far = |under: Colour| (0..3).any(|i| (own[i] - under[i]).abs() > step);
        far(self.low) || far(self.high)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Colour = [0.0; 3];
    const GREY: Colour = [0.5; 3];

    fn plain(ink: Ink, alpha: f32) -> Mark {
        Mark {
            ink,
            alpha,
            blend: Blend::Normal,
            partly: false,
            apart: false,
        }
    }

    fn mark(own: Colour, alpha: f32, blend: Blend) -> Mark {
        Mark {
            blend,
            ..plain(Ink::Colour(own), alpha)
        }
    }

    #[test]
    fn a_colour_shows_by_its_distance_and_its_opacity() {
        let white = Shade::of(WHITE);
        for (own, alpha, shows) in [
            (BLACK, 1.0, true),
            (BLACK, 0.05, true),
            (BLACK, 0.03, false),
            (WHITE, 1.0, false),
            ([1.0, 1.0, 0.9], 1.0, true),
            ([1.0, 1.0, 0.97], 1.0, false),
        ] {
            assert_eq!(
                white.shows(&mark(own, alpha, Blend::Normal)),
                shows,
                "{own:?} {alpha}"
            );
        }
    }

    #[test]
    fn in_a_group_the_page_may_not_count() {
        let alone = mark(BLACK, 1.0, Blend::Screen);
        let grouped = Mark {
            apart: true,
            ..alone
        };
        let white = Shade::of(WHITE);
        assert!(!white.shows(&alone) && white.shows(&grouped));
        assert!(white.under(&grouped).is_far(WHITE, 0.5));
    }

    /// Which text shows over a painted box, by the formulas of 11.3.5.
    #[test]
    fn black_and_white_show_in_the_modes_that_change_their_ground() {
        use Blend::*;
        let on = |under: Colour, own: Colour| {
            let modes = [
                Multiply, Screen, Overlay, Darken, Lighten, ColorDodge, ColorBurn, HardLight,
                SoftLight, Difference, Exclusion, Hue, Saturation, Color, Luminosity,
            ];
            let shows = |mode: &Blend| Shade::of(under).shows(&mark(own, 1.0, *mode));
            modes.into_iter().filter(shows).collect::<Vec<_>>()
        };
        assert_eq!(
            on(WHITE, BLACK),
            [Multiply, Darken, ColorBurn, HardLight, Luminosity]
        );
        assert_eq!(on(WHITE, WHITE), [Difference, Exclusion]);
        assert_eq!(
            on(BLACK, WHITE),
            [Screen, Lighten, ColorDodge, HardLight, Difference, Exclusion, Luminosity]
        );
        assert_eq!(on(BLACK, BLACK), []);
    }

    #[test]
    fn paper_is_white_or_nothing() {
        // In a viewer for which it is nothing, the letters have their own colour.
        let black = mark(BLACK, 1.0, Blend::Lighten);
        assert!(Shade::PAPER.shows(&black) && !Shade::of(WHITE).shows(&black));
        assert!(!Shade::PAPER.shows(&mark(WHITE, 1.0, Blend::Multiply)));
        // Once it is painted, all agree.
        let painted = Shade::PAPER.under(&mark(WHITE, 1.0, Blend::Normal));
        assert_eq!(painted, Shade::of(WHITE));
    }

    #[test]
    fn a_place_has_all_colours_that_it_may_have() {
        let picture = Shade::PAPER.under(&plain(Ink::Unknown, 1.0));
        assert_eq!(picture, Shade::ANY);
        assert!(picture.shows(&mark(WHITE, 1.0, Blend::Normal)));
        // A picture that lets nearly all light through changes nothing.
        let faint = Shade::PAPER.under(&plain(Ink::Unknown, 0.02));
        assert!(!faint.shows(&mark(WHITE, 1.0, Blend::Normal)));
        // A dashed line leaves the ground free or not.
        let dashed = |own| Mark {
            partly: true,
            ..mark(own, 1.0, Blend::Normal)
        };
        assert!(!Shade::PAPER
            .under(&dashed(WHITE))
            .shows(&mark(WHITE, 1.0, Blend::Normal)));
        let black = Shade::PAPER.under(&dashed(BLACK));
        assert!(black.shows(&mark(WHITE, 1.0, Blend::Normal)));
        assert!(black.shows(&mark(BLACK, 1.0, Blend::Normal)));
        assert!(black.shows(&mark(GREY, 1.0, Blend::Normal)));
    }

    /// The part that `through` gives is never less than what is left.
    #[test]
    fn a_cover_leaves_no_more_than_it_says() {
        use Blend::*;
        let steps = [0.0, 0.03, 0.2, 0.5, 0.7, 0.98, 1.0];
        for blend in [
            Normal, Multiply, Screen, HardLight, Darken, Lighten, Exclusion,
        ] {
            for own in steps {
                for alpha in [0.3, 0.9, 1.0] {
                    let cover = mark([own; 3], alpha, blend);
                    for a in steps {
                        for b in steps {
                            let over = |v: f32| Shade::of([v; 3]).under(&cover).low[0];
                            let left = (over(a) - over(b)).abs();
                            let most = cover.through() * (a - b).abs();
                            assert!(left <= most + SAME, "{blend:?} {own} {alpha} {a} {b}");
                        }
                    }
                }
            }
        }
        assert_eq!(mark(WHITE, 1.0, Normal).through(), 0.0);
        assert_eq!(mark(BLACK, 1.0, Multiply).through(), 0.0);
        assert_eq!(mark([1.0, 1.0, 0.0], 1.0, Multiply).through(), 1.0);
    }

    #[test]
    fn the_first_known_mode_of_a_list_counts() {
        let name = |name: &str| Object::Name(name.into());
        let list = |names: &[&str]| Object::Array(names.iter().map(|n| name(n)).collect());
        assert_eq!(Blend::of(&name("Screen")), Blend::Screen);
        assert_eq!(Blend::of(&name("Shiny")), Blend::Normal);
        assert_eq!(
            Blend::of(&list(&["Shiny", "Multiply", "Screen"])),
            Blend::Multiply
        );
        assert_eq!(Blend::of(&list(&[])), Blend::Normal);
        assert_eq!(Blend::of(&Object::Null), Blend::Normal);
    }
}
