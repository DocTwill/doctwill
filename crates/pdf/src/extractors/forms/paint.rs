//! Whether what a page paints is light or dark.
//!
//! A form fills its boxes with white before it draws their lines, and very often it takes the white
//! from a colour space of its own. The reader of paths knew the colours of the device alone and took
//! every other one for black.
use crate::document::PdfDocument;
use crate::layout::Color;
use crate::object::Object;

/// What the numbers of a colour mean.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Space {
    /// Light, or the four inks of a printer, by their number.
    #[default]
    Light,
    /// Lightness first, from 0 to 100.
    Lab,
    /// The amount of a colour of its own (Separation, DeviceN).
    Tint,
    /// A pattern, or a number in a list of colours.
    Unknown,
}

const GRAY: Color = Color {
    r: 0.5,
    g: 0.5,
    b: 0.5,
};

impl Space {
    pub(crate) fn first(self) -> Color {
        match self {
            Self::Unknown => GRAY,
            _ => Color::new(0.0, 0.0, 0.0),
        }
    }

    /// The colour with these numbers. What cannot be told is gray.
    pub(crate) fn color(self, numbers: &[f32]) -> Color {
        let gray = |light: f32| Color::new(light, light, light);
        match (self, numbers) {
            (Self::Light, &[light]) => gray(light),
            (Self::Light, &[r, g, b]) => Color::new(r, g, b),
            (Self::Light, &[c, m, y, k]) => {
                let (r, g, b) = crate::color::cmyk_to_rgb(c, m, y, k);
                Color::new(r, g, b)
            }
            (Self::Lab, &[light, ..]) => gray(light / 100.0),
            (Self::Tint, tints) if !tints.is_empty() => {
                gray(1.0 - tints.iter().copied().fold(0.0, f32::max).min(1.0))
            }
            _ => GRAY,
        }
    }
}

impl PdfDocument {
    /// The colour space with a name in some resources (ISO 32000-1, 8.6).
    pub(crate) fn space_of(&self, resources: Option<&Object>, name: &str) -> Space {
        let family = |object: &Object| {
            let object = self.held(object).ok()?;
            let first = object.as_array().and_then(|parts| parts.first());
            first.unwrap_or(&*object).as_name().map(str::to_owned)
        };
        let known = |family: &str| match family {
            "DeviceGray" | "CalGray" | "DeviceRGB" | "CalRGB" | "DeviceCMYK" | "ICCBased" => {
                Some(Space::Light)
            }
            "Lab" => Some(Space::Lab),
            "Separation" | "DeviceN" => Some(Space::Tint),
            "Pattern" | "Indexed" => Some(Space::Unknown),
            _ => None,
        };
        // The list can hold thousands of names, so it is looked at where it stands.
        let named = || {
            let resources = self.held(resources?).ok()?;
            let spaces = self.held(resources.as_dict()?.get("ColorSpace")?).ok()?;
            known(&family(spaces.as_dict()?.get(name)?)?)
        };
        known(name).or_else(named).unwrap_or(Space::Unknown)
    }
}
