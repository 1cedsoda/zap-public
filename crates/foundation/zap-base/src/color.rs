/// A color in sRGB with straight (not premultiplied) alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

const NAMED: [(&str, Rgba); 18] = [
    ("aqua", Rgba::opaque(0, 255, 255)),
    ("black", Rgba::BLACK),
    ("blue", Rgba::opaque(0, 0, 255)),
    ("fuchsia", Rgba::opaque(255, 0, 255)),
    ("gray", Rgba::opaque(128, 128, 128)),
    ("green", Rgba::opaque(0, 128, 0)),
    ("grey", Rgba::opaque(128, 128, 128)),
    ("lime", Rgba::opaque(0, 255, 0)),
    ("maroon", Rgba::opaque(128, 0, 0)),
    ("navy", Rgba::opaque(0, 0, 128)),
    ("olive", Rgba::opaque(128, 128, 0)),
    ("orange", Rgba::opaque(255, 165, 0)),
    ("purple", Rgba::opaque(128, 0, 128)),
    ("red", Rgba::opaque(255, 0, 0)),
    ("silver", Rgba::opaque(192, 192, 192)),
    ("teal", Rgba::opaque(0, 128, 128)),
    ("white", Rgba::WHITE),
    ("yellow", Rgba::opaque(255, 255, 0)),
];
impl Rgba {
    pub const BLACK: Rgba = Rgba::opaque(0, 0, 0);
    pub const WHITE: Rgba = Rgba::opaque(255, 255, 255);
    pub const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Rgba {
        Rgba { r, g, b, a }
    }

    pub const fn opaque(r: u8, g: u8, b: u8) -> Rgba {
        Rgba { r, g, b, a: 255 }
    }

    /// Reads `#rgb`, `#rrggbb`, `#rrggbbaa` or one of the basic color names of CSS.
    pub fn from_css(text: &str) -> Option<Rgba> {
        let Some(hex) = text.strip_prefix('#') else {
            return NAMED
                .iter()
                .find(|(name, _)| text.eq_ignore_ascii_case(name))
                .map(|(_, color)| *color);
        };
        let digits: Vec<u8> = hex
            .chars()
            .map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok()))
            .collect::<Option<_>>()?;
        match digits[..] {
            [r, g, b] => Some(Rgba::opaque(r * 17, g * 17, b * 17)),
            [r, s, g, h, b, c] => Some(Rgba::opaque(r * 16 + s, g * 16 + h, b * 16 + c)),
            [r, s, g, h, b, c, a, d] => Some(Rgba::new(r * 16 + s, g * 16 + h, b * 16 + c, a * 16 + d)),
            _ => None,
        }
    }
    pub const fn with_alpha(self, a: u8) -> Rgba {
        Rgba { a, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::Rgba;

    #[test]
    fn css_colors_are_read() {
        assert_eq!(Rgba::from_css("#fA0"), Some(Rgba::opaque(255, 170, 0)));
        assert_eq!(Rgba::from_css("#2563d9"), Some(Rgba::opaque(0x25, 0x63, 0xd9)));
        assert_eq!(
            Rgba::from_css("#2563d980"),
            Some(Rgba::new(0x25, 0x63, 0xd9, 0x80))
        );
        assert_eq!(Rgba::from_css("Red"), Some(Rgba::opaque(255, 0, 0)));
        for bad in ["", "#", "#12345", "#ggg", "#é00", "2563d9", "reddish"] {
            assert_eq!(Rgba::from_css(bad), None, "{bad}");
        }
    }
}
