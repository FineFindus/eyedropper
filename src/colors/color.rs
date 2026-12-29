use core::fmt;
use std::{borrow::Cow, str::FromStr};

use glib::variant::{FromVariant, ToVariant};
use gtk::glib::{self, Variant, variant::StaticVariantType};
use palette::IntoColor;

use super::parser;

/// Eyedropper's internal color representation.
///
/// Utility struct to
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Color(palette::Srgba);

impl std::ops::Deref for Color {
    type Target = palette::Srgba;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Color {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Color {
    /// Create a new Color object with an alpha value.
    pub fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self(palette::Srgba::new(
            red as f32 / 255.0,
            green as f32 / 255.0,
            blue as f32 / 255.0,
            alpha as f32 / 255.0,
        ))
    }

    /// Create a new Color object from `RGB` values with an alpha value.
    ///
    /// All values are expected to be in the `[0-1]` range.
    pub fn rgba_f32(red: f32, green: f32, blue: f32, alpha: f32) -> Self {
        Self(palette::Srgba::new(red, green, blue, alpha))
    }

    /// Generate a random color.
    ///
    /// Although the RGB values will be randomized, the alpha value will be maximized,
    /// so the color will not be transparent.
    pub fn random() -> Self {
        Self::rgba(
            rand::random::<u8>(),
            rand::random::<u8>(),
            rand::random::<u8>(),
            255,
        )
    }

    pub fn from_palette(color: impl palette::IntoColor<palette::Srgba>) -> Self {
        Self(color.into_color())
    }

    pub fn hex(&self) -> String {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            (self.color.red * 255.0) as u8,
            (self.color.green * 255.0) as u8,
            (self.color.blue * 255.0) as u8,
            (self.alpha * 255.0) as u8,
        )
    }

    /// Convert the color to the LMS color space.
    ///
    /// LMS (long, medium short) is a a color space, that
    /// represents the cones in the human eyes.
    ///
    /// The conversion uses the formula form [Fundamentals of Imaging Colour Spaces](https://www.uni-weimar.de/fileadmin/user/fak/medien/professuren/Computer_Graphics/3-ima-color-spaces17.pdf)
    /// The matrix is assumed to be under [Illuminant::E].
    pub fn to_lms(self) -> (f32, f32, f32) {
        //TODO: remove this once palette supports LMS in the next version
        let xyz: palette::Xyz = self.color.into_color();

        //TODO: use illuminant depended matrices, found here http://brucelindbloom.com/index.html?Eqn_ChromAdapt.html
        let long = xyz.x * 0.3897 + xyz.y * 0.6890 + xyz.z * -0.0787;
        let medium = xyz.x * -0.2298 + xyz.y * 1.1834 + xyz.z * 0.0464;
        let short = xyz.x * 0.0 + xyz.y * 0.0 + xyz.z * 1.0;

        (long, medium, short)
    }

    pub fn from_lms(long: f32, medium: f32, short: f32, alpha: u8) -> Self {
        let x = long * 1.9102 + medium * -1.1121 + short * 0.2019;
        let y = long * 0.3710 + medium * 0.6291 + short * 0.0;
        let z = long * 0.0 + medium * 0.0 + short * 1.0;

        // palette uses xyz in [0,1] range
        Color::from_palette(palette::Xyza::new(
            x / 100.0,
            y / 100.0,
            z / 100.0,
            alpha as f32 / 255.0,
        ))
    }

    pub fn is_approx_eq(&self, other: &Self, epsilon: f32) -> bool {
        (self.0.red - other.0.red).abs() <= epsilon
            && (self.0.green - other.0.green).abs() <= epsilon
            && (self.0.blue - other.0.blue).abs() <= epsilon
            && (self.0.alpha - other.0.alpha).abs() <= epsilon
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "#{:02x}{:02x}{:02x}",
            (self.color.red * 255.0) as u8,
            (self.color.green * 255.0) as u8,
            (self.color.blue * 255.0) as u8,
        )
    }
}

impl From<gtk::gdk::RGBA> for Color {
    fn from(color: gtk::gdk::RGBA) -> Self {
        Color::rgba(
            (255f32 * color.red()) as u8,
            (255f32 * color.green()) as u8,
            (255f32 * color.blue()) as u8,
            (255f32 * color.alpha()) as u8,
        )
    }
}

impl From<Color> for gtk::gdk::RGBA {
    fn from(color: Color) -> Self {
        gtk::gdk::RGBA::new(color.red, color.green, color.blue, color.alpha)
    }
}

impl StaticVariantType for Color {
    fn static_variant_type() -> Cow<'static, glib::VariantTy> {
        <(f64, f64, f64, f64)>::static_variant_type()
    }
}

impl ToVariant for Color {
    fn to_variant(&self) -> gtk::glib::Variant {
        (
            self.red as f64,
            self.green as f64,
            self.blue as f64,
            self.alpha as f64,
        )
            .to_variant()
    }
}

impl From<Color> for Variant {
    fn from(color: Color) -> Self {
        color.to_variant()
    }
}

impl FromVariant for Color {
    fn from_variant(variant: &gtk::glib::Variant) -> Option<Self> {
        let (red, green, blue, alpha) = variant.get::<(f64, f64, f64, f64)>()?;

        Some(Self(palette::Srgba::new(
            red as f32,
            green as f32,
            blue as f32,
            alpha as f32,
        )))
    }
}

impl FromStr for Color {
    type Err = ColorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let rgb = parser::hex_color(s, super::position::AlphaPosition::End)
            .map_err(|_error| ColorError::HexConversion("Failed to parse string".to_string()))?;
        Ok(rgb.1)
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ColorError {
    HexConversion(String),
    ParsingError(String),
}

impl From<nom::Err<nom::error::Error<&str>>> for ColorError {
    fn from(value: nom::Err<nom::error::Error<&str>>) -> Self {
        Self::ParsingError(value.to_string())
    }
}

impl<I, O, E> From<nom::IResult<I, O, E>> for ColorError {
    fn from(_error: Result<(I, O), nom::Err<E>>) -> Self {
        Self::ParsingError(String::new())
    }
}

impl From<std::num::ParseIntError> for ColorError {
    fn from(error: std::num::ParseIntError) -> Self {
        Self::HexConversion(error.to_string())
    }
}

impl fmt::Display for ColorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ColorError::ParsingError(err) | ColorError::HexConversion(err) => write!(f, "{}", err),
        }
    }
}
