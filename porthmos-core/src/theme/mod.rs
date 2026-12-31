const MID_LUMINANCE: f64 = 0.179;
const READABLE_CONTRAST: f64 = 4.5;
const CUBE_STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn parse(text: &str) -> Option<Rgb> {
        let digits = text.strip_prefix('#')?;
        if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let channel = |range: std::ops::Range<usize>| u8::from_str_radix(&digits[range], 16).ok();
        Some(Rgb(channel(0..2)?, channel(2..4)?, channel(4..6)?))
    }

    fn luminance(self) -> f64 {
        let linear = |channel: u8| {
            let value = f64::from(channel) / 255.0;
            if value <= 0.03928 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(self.0) + 0.7152 * linear(self.1) + 0.0722 * linear(self.2)
    }

    pub fn contrast(self, other: Rgb) -> f64 {
        let (first, second) = (self.luminance(), other.luminance());
        let (lighter, darker) = if first >= second { (first, second) } else { (second, first) };
        (lighter + 0.05) / (darker + 0.05)
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    pub fn is_light(self) -> bool {
        self.luminance() > MID_LUMINANCE
    }

    pub fn readable_on(self, background: Rgb) -> Rgb {
        let toward: u16 = if background.is_light() { 0 } else { 255 };
        let step = |channel: u8| ((u16::from(channel) * 9 + toward) / 10) as u8;
        let mut color = self;
        for _ in 0..20 {
            if color.contrast(background) >= READABLE_CONTRAST {
                break;
            }
            color = Rgb(step(color.0), step(color.1), step(color.2));
        }
        color
    }

    pub fn nearest_indexed(self) -> u8 {
        let Rgb(red, green, blue) = self;
        let level = |value: u8| -> u8 {
            (0..6u8).min_by_key(|i| (i32::from(CUBE_STEPS[usize::from(*i)]) - i32::from(value)).abs()).unwrap_or(0)
        };
        let cube = |r: u8, g: u8, b: u8| 16 + 36 * r + 6 * g + b;
        let cube_index = cube(level(red), level(green), level(blue));
        let cube_rgb = |index: u8| {
            let offset = index - 16;
            let step = |position: u8| i32::from(CUBE_STEPS[usize::from(position)]);
            (step(offset / 36), step(offset / 6 % 6), step(offset % 6))
        };
        let distance = |(r, g, b): (i32, i32, i32)| {
            (r - i32::from(red)).pow(2) + (g - i32::from(green)).pow(2) + (b - i32::from(blue)).pow(2)
        };

        let average = (i32::from(red) + i32::from(green) + i32::from(blue)) / 3;
        let grey_step = ((average - 8 + 5) / 10).clamp(0, 23) as u8;
        let grey_value = 8 + 10 * i32::from(grey_step);
        let grey_index = 232 + grey_step;

        if distance((grey_value, grey_value, grey_value)) < distance(cube_rgb(cube_index)) {
            grey_index
        } else {
            cube_index
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeBase {
    #[default]
    System,
    Dark,
    HighContrast,
    Light,
}

impl ThemeBase {
    pub const NAMES: [&'static str; 4] = ["dark", "high-contrast", "light", "system"];

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "dark" => Some(Self::Dark),
            "high-contrast" => Some(Self::HighContrast),
            "light" => Some(Self::Light),
            "system" => Some(Self::System),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => Self::NAMES[0],
            Self::HighContrast => Self::NAMES[1],
            Self::Light => Self::NAMES[2],
            Self::System => Self::NAMES[3],
        }
    }
}

#[cfg(test)]
mod tests;
