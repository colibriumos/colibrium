//! The look of the desktop: a theme, and an accent the person picked over
//! it.
//!
//! A theme is a file of values and nothing else. It gives some of the
//! names [desktop.css](desktop.css) sets on `:root` a new value: a colour,
//! a corner, a font, a line, a shadow. The desktop reads those values out
//! and writes them into the look every app links, so every app follows,
//! one of the desktop's or not. A theme holds no rule of its own and
//! names no address, so it can load nothing and can read nothing of a
//! page.
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The desktop's look, which every app can link as `/desktop.css`. Its
/// first `:root` holds every value a theme may change.
pub const BASE: &str = include_str!("desktop.css");
/// The folder of themes that comes with the desktop, beside its programs.
pub const OURS: &str = "themes";
/// The person's own themes, a folder among their choices.
pub const THEIRS: &str = "themes";
/// The theme when none was chosen. It changes nothing.
pub const USUAL: &str = "sheer";
/// The most themes listed.
const MOST: usize = 60;
/// The longest value a theme may give a name.
const LONG: usize = 600;
/// What a value may call. Nothing here names an address or reads a page.
const CALLS: [&str; 22] = [
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "oklch",
    "oklab",
    "color",
    "color-mix",
    "light-dark",
    "calc",
    "min",
    "max",
    "clamp",
    "var",
    "linear",
    "cubic-bezier",
    "steps",
    "linear-gradient",
    "radial-gradient",
    "conic-gradient",
    "blur",
    "saturate",
];
/// The colours other programs can be given, as GNOME's setting names them.
const NAMED: [(&str, [u8; 3]); 9] = [
    ("blue", [0x35, 0x84, 0xe4]),
    ("teal", [0x21, 0x90, 0xa4]),
    ("green", [0x3a, 0x94, 0x4a]),
    ("yellow", [0xc8, 0x88, 0x00]),
    ("orange", [0xed, 0x5b, 0x00]),
    ("red", [0xe6, 0x2d, 0x42]),
    ("pink", [0xd5, 0x61, 0x99]),
    ("purple", [0x91, 0x41, 0xac]),
    ("slate", [0x6f, 0x83, 0x96]),
];

/// A name and the value it is given.
pub type Value = (String, String);

/// One theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// Its file's name without the ending, which is how it is chosen.
    pub id: String,
    /// What the person reads.
    pub name: String,
    /// One line on what it is like, from the first comment in its file.
    pub about: String,
    /// Whether it is one of the person's own.
    pub own: bool,
    /// The values it changes.
    pub values: Vec<Value>,
}

/// What the person chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub theme: String,
    /// A colour picked over the theme's own accent.
    pub accent: Option<[u8; 3]>,
}

impl Default for Chosen {
    fn default() -> Self {
        Chosen {
            theme: USUAL.to_owned(),
            accent: None,
        }
    }
}

/// A colour with how solid it is, from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colour(pub u8, pub u8, pub u8, pub f64);

impl Colour {
    /// As the toolkit and the compositor's settings read a colour.
    pub fn rgba(self) -> String {
        format!("rgba({}, {}, {}, {:.3})", self.0, self.1, self.2, self.3)
    }

    /// Eight hex digits, as the compositor reads a colour.
    pub fn hex(self) -> String {
        let solid = (self.3.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("{:02x}{:02x}{:02x}{solid:02x}", self.0, self.1, self.2)
    }

    /// This colour with `share` of `other` in it.
    pub fn with(self, other: Colour, share: f64) -> Colour {
        let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * share).round();
        Colour(
            mix(self.0, other.0) as u8,
            mix(self.1, other.1) as u8,
            mix(self.2, other.2) as u8,
            self.3,
        )
    }
}

/// The values the desktop's own cards and the compositor are drawn with.
/// They are not pages, so they are given plain colours and sizes.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub ground: Colour,
    pub ink: Colour,
    pub accent: Colour,
    pub on_accent: Colour,
    pub warn: Colour,
    /// The corner of a control, of a card and of a panel, in pixels.
    pub round: f64,
    pub large: f64,
    pub panel: f64,
    /// The ends of a switch and its handle.
    pub knob: f64,
    /// The type, as a list of families.
    pub text: String,
    /// Whether a sheet of glass throws a shadow.
    pub shade: bool,
    /// Whether there is glass at all: what is behind a see-through window is blurred.
    pub glass: bool,
}

/// Where the person's choice is kept.
pub fn choice() -> Option<PathBuf> {
    crate::place::choice("look")
}

/// The person's own folder of themes.
pub fn theirs() -> Option<PathBuf> {
    crate::place::choice(THEIRS)
}

/// The look without its comments.
fn bare(css: &str) -> String {
    let mut bare = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        bare.push_str(&rest[..start]);
        rest = rest[start + 2..]
            .split_once("*/")
            .map_or("", |(_, after)| after);
    }
    bare + rest
}

/// Every `--name: value` in the first `:root` of a sheet, in its order.
/// Nothing else in the sheet is read.
pub fn values(css: &str) -> Vec<Value> {
    let bare = bare(css);
    let inside = bare
        .split_once(":root")
        .and_then(|(_, after)| after.split_once('{'))
        .map_or("", |(_, inside)| inside.split('}').next().unwrap_or(""));
    let pairs = inside.split(';').filter_map(|pair| pair.split_once(':'));
    let named = pairs.map(|(name, value)| {
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        (name.trim().to_owned(), value)
    });
    named
        .filter(|(name, value)| name.starts_with("--") && !value.is_empty())
        .collect()
}

/// Whether a theme may give this name this value. The name is one the
/// desktop's look already has. The value is plain: it calls only what
/// draws a colour, a size, a curve or a gradient.
pub fn safe(known: &[Value], name: &str, value: &str) -> bool {
    let plain =
        |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-';
    if !known.iter().any(|(each, _)| each == name) || !name.chars().all(plain) {
        return false;
    }
    if value.len() > LONG || value.chars().any(|sign| "{}<>\\@;!".contains(sign)) {
        return false;
    }
    // Every word that is followed by an opening bracket is something called.
    let mut word = String::new();
    for letter in value.chars() {
        match letter {
            '(' if !word.is_empty() && !CALLS.contains(&word.to_ascii_lowercase().as_str()) => {
                return false;
            }
            letter if letter.is_ascii_alphanumeric() || letter == '-' || letter == '_' => {
                word.push(letter);
            }
            _ => word.clear(),
        }
    }
    true
}

/// A file's name as the person reads it: "night-city" is "Night City".
fn name(id: &str) -> String {
    let words = id.split('-').filter(|word| !word.is_empty()).map(|word| {
        let mut letters = word.chars();
        let first = letters.next().map(|first| first.to_uppercase().to_string());
        first.unwrap_or_default() + letters.as_str()
    });
    words.collect::<Vec<_>>().join(" ")
}

/// The first comment of a theme's file, as one line.
fn about(css: &str) -> String {
    let said = css
        .split_once("/*")
        .and_then(|(_, after)| after.split_once("*/"))
        .map_or("", |(said, _)| said);
    let line = said.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(120).collect()
}

/// Reads one theme. Values it may not give are left out.
pub fn theme(known: &[Value], id: &str, css: &str, own: bool) -> Theme {
    // The native cards and compositor must be able to read the same
    // values as WebKit. Richer expressions still work for web-only tokens.
    let mut given: Vec<Value> = values(css)
        .into_iter()
        .filter(|(name, value)| safe(known, name, value))
        .collect();
    let mut all = known.to_vec();
    all.extend(given.iter().cloned());
    for name in [
        "--ground",
        "--ink",
        "--accent",
        "--on-accent",
        "--warn",
        "--round",
        "--round-large",
        "--round-panel",
        "--round-knob",
        "--glass-blur",
    ] {
        let valid = |value: &str| match name {
            "--ground" | "--ink" | "--accent" | "--on-accent" | "--warn" => colour(value).is_some(),
            _ => size(value).is_some(),
        };
        if !resolved(&all, name).as_deref().is_some_and(valid) {
            given.retain(|(key, _)| key != name);
            // Even the default may reference a palette entry the theme changed.
            if let Some(default) = resolved(known, name) {
                given.push((name.to_owned(), default));
            }
        }
    }

    Theme {
        id: id.to_owned(),
        name: name(id),
        about: about(css),
        own,
        values: given,
    }
}

/// The themes in the desktop's folder and in the person's, by name, the
/// usual one first. One of the person's stands in for one of the
/// desktop's of the same name.
pub fn themes(ours: &Path, theirs: Option<&Path>) -> Vec<Theme> {
    let known = values(BASE);
    let mut found: Vec<Theme> = Vec::new();
    for (folder, own) in [(Some(ours), false), (theirs, true)] {
        let files = folder.and_then(|folder| fs::read_dir(folder).ok());
        for file in files
            .into_iter()
            .flatten()
            .flatten()
            .map(|file| file.path())
        {
            let plain = |id: &&str| {
                let letter = |letter: char| {
                    letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-'
                };
                !id.is_empty() && id.len() <= 40 && id.chars().all(letter)
            };
            let id = file
                .file_stem()
                .and_then(|stem| stem.to_str())
                .filter(plain);
            let sheet = file.extension().is_some_and(|ending| ending == "css") && file.is_file();
            let (Some(id), true) = (id, sheet) else {
                continue;
            };
            // A theme is small. A large file is not one.
            let small = fs::metadata(&file).is_ok_and(|about| about.len() <= 64 * 1024);
            let Some(css) = small.then(|| fs::read_to_string(&file).ok()).flatten() else {
                continue;
            };
            found.retain(|theme| theme.id != id);
            found.push(theme(&known, id, &css, own));
        }
    }
    if !found.iter().any(|theme| theme.id == USUAL) {
        found.push(theme(&known, USUAL, "", false));
    }
    found.sort_by_key(|theme| (theme.id != USUAL, theme.name.to_lowercase()));
    found.truncate(MOST);
    found
}

/// A colour written as `#rrggbb`, which is how a page names an accent.
pub fn hex(colour: &str) -> Option<[u8; 3]> {
    let digits = colour
        .strip_prefix('#')
        .filter(|digits| digits.len() == 6)?;
    let part = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// Reads the person's choice. Anything that cannot be read is the usual.
pub fn chosen(state: &Path) -> Chosen {
    let mut chosen = Chosen::default();
    let kept = fs::read_to_string(state).unwrap_or_default();
    for (key, value) in kept.lines().filter_map(|line| line.split_once(' ')) {
        match key {
            "theme" => chosen.theme = value.trim().to_owned(),
            "accent" => chosen.accent = hex(value.trim()),
            _ => {}
        }
    }
    chosen
}

/// Keeps the person's choice. The file is written beside its place and
/// moved there, so no reader sees half of it.
pub fn keep(state: &Path, chosen: &Chosen) -> std::io::Result<()> {
    let folder = state.parent().ok_or(std::io::ErrorKind::NotFound)?;
    fs::create_dir_all(folder)?;
    let mut kept = format!("theme {}\n", chosen.theme);
    if let Some([red, green, blue]) = chosen.accent {
        kept.push_str(&format!("accent #{red:02x}{green:02x}{blue:02x}\n"));
    }
    let next = folder.join(format!(".look.{}", std::process::id()));
    fs::write(&next, kept).and_then(|()| fs::rename(&next, state))
}

/// How bright a colour is to the eye, from 0 to 1.
fn bright([red, green, blue]: [u8; 3]) -> f64 {
    let part = |part: u8| {
        let share = f64::from(part) / 255.0;
        match share <= 0.04045 {
            true => share / 12.92,
            false => ((share + 0.055) / 1.055).powf(2.4),
        }
    };
    0.2126 * part(red) + 0.7152 * part(green) + 0.0722 * part(blue)
}

/// What is written on a colour so it can be read: near black or white.
pub fn over(colour: [u8; 3]) -> &'static str {
    let background = bright(colour) + 0.05;
    let dark = bright([0x14, 0x10, 0x1a]) + 0.05;
    match background / dark > 1.05 / background {
        true => "#14101a",
        false => "#ffffff",
    }
}

/// What a picked accent adds to a theme: the colour, what is written on
/// it, and the lighter light that goes beside it.
pub fn picked([red, green, blue]: [u8; 3]) -> Vec<Value> {
    let colour = format!("#{red:02x}{green:02x}{blue:02x}");
    let pair = |name: &str, value: String| (name.to_owned(), value);
    vec![
        pair(
            "--glint",
            format!("color-mix(in oklab, {colour} 38%, white)"),
        ),
        pair("--knob-on", "var(--on-accent)".to_owned()),
        pair("--on-accent", over([red, green, blue]).to_owned()),
        pair("--accent", colour),
    ]
}

/// The part of the look that a theme and a picked accent add. It comes
/// after the desktop's own values, in the same layer, so it wins over them
/// and an app's own rules still win over it.
pub fn sheet(theme: &[Value], accent: Option<[u8; 3]>) -> String {
    let picked = accent.map(picked).unwrap_or_default();
    let lines = theme
        .iter()
        .chain(&picked)
        .map(|(name, value)| format!("    {name}: {value};\n"));
    format!(
        "@layer desktop {{\n  :root {{\n{}  }}\n}}\n",
        lines.collect::<String>()
    )
}

/// The value a name ends up with, with every `var()` in it filled in.
/// None when the name is not given, or leads round in a circle.
pub fn resolved(values: &[Value], name: &str) -> Option<String> {
    fn fill(values: &[Value], name: &str, deep: u8, remaining: &mut usize) -> Option<String> {
        // A depth limit alone still lets a repeated reference fan out.
        *remaining = remaining.checked_sub(1)?;
        let given = values.iter().rev().find(|(each, _)| each == name)?;
        let mut value = given.1.clone();
        while let Some(start) = value.find("var(") {
            let end = start + value[start..].find(')')?;
            let inside = value[start + 4..end].to_owned();
            let (other, spare) = match inside.split_once(',') {
                Some((other, spare)) => (other.trim(), Some(spare.trim().to_owned())),
                None => (inside.trim(), None),
            };
            let filled = match deep {
                0 => None,
                _ => fill(values, other, deep - 1, remaining),
            };
            value.replace_range(start..=end, &filled.or(spare)?);
        }
        Some(value)
    }
    fill(values, name, 8, &mut 64)
}

/// Reads a plain colour: hex, `rgb()` either way it is written, or
/// `transparent`. A colour that is worked out, as with `color-mix`, is not read.
pub fn colour(value: &str) -> Option<Colour> {
    let value = value.trim();
    if value == "transparent" {
        return Some(Colour(0, 0, 0, 0.0));
    }
    if let Some(digits) = value.strip_prefix('#') {
        let wide: String = match digits.len() {
            3 | 4 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
            _ => digits.to_owned(),
        };
        let part = |at: usize| u8::from_str_radix(wide.get(at..at + 2)?, 16).ok();
        let solid = match wide.len() {
            6 => 255,
            8 => part(6)?,
            _ => return None,
        };
        return Some(Colour(
            part(0)?,
            part(2)?,
            part(4)?,
            f64::from(solid) / 255.0,
        ));
    }
    let inside = value
        .strip_prefix("rgba(")
        .or_else(|| value.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inside
        .split(|sign: char| sign == ',' || sign == '/' || sign.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect();
    let part = |at: usize| {
        parts
            .get(at)?
            .parse::<f64>()
            .ok()
            .map(|part| part.clamp(0.0, 255.0) as u8)
    };
    let solid = match parts.get(3) {
        None => 1.0,
        Some(solid) => match solid.strip_suffix('%') {
            Some(percent) => percent.parse::<f64>().ok()? / 100.0,
            None => solid.parse::<f64>().ok()?,
        },
    };
    (parts.len() == 3 || parts.len() == 4).then_some(())?;
    Some(Colour(part(0)?, part(1)?, part(2)?, solid.clamp(0.0, 1.0)))
}

/// Reads a plain size in pixels. The look's text is 18 pixels, so that is one rem.
pub fn size(value: &str) -> Option<f64> {
    let value = value.trim();
    let read = |number: &str| {
        number
            .parse::<f64>()
            .ok()
            .filter(|size| size.is_finite() && *size >= 0.0)
    };
    match (value.strip_suffix("px"), value.strip_suffix("rem")) {
        (Some(pixels), _) => read(pixels),
        (_, Some(rems)) => read(rems).map(|rems| rems * 18.0),
        _ => read(value).filter(|size| *size == 0.0),
    }
}

/// The values the cards and the compositor are drawn with, from the
/// desktop's own, a theme's and a picked accent. What a theme gives in a
/// way that cannot be read here stays as the desktop has it.
pub fn drawn(theme: &[Value], accent: Option<[u8; 3]>) -> Drawn {
    let own = values(BASE);
    let mut all = own.clone();
    all.extend(theme.iter().cloned());
    all.extend(accent.map(picked).unwrap_or_default());
    let shade = |name: &str| {
        let read = |values: &[Value]| resolved(values, name).as_deref().and_then(colour);
        read(&all)
            .or_else(|| read(&own))
            .unwrap_or(Colour(128, 128, 128, 1.0))
    };
    let wide = |name: &str| {
        let read = |values: &[Value]| resolved(values, name).as_deref().and_then(size);
        read(&all).or_else(|| read(&own)).unwrap_or(0.0)
    };
    let text = resolved(&all, "--text").unwrap_or_default();
    Drawn {
        ground: shade("--ground"),
        ink: shade("--ink"),
        accent: shade("--accent"),
        on_accent: shade("--on-accent"),
        warn: shade("--warn"),
        round: wide("--round"),
        large: wide("--round-large"),
        panel: wide("--round-panel"),
        knob: wide("--round-knob"),
        text,
        shade: resolved(&all, "--glass-shade").is_none_or(|shade| shade != "none"),
        glass: wide("--glass-blur") > 0.0,
    }
}

/// The themes there are, and which the person chose. The desktop's own
/// come with it.
pub fn all() -> (Vec<Theme>, Chosen) {
    let ours = crate::place::shared(OURS);
    let found = themes(&ours.unwrap_or_default(), theirs().as_deref());
    let chosen = choice().map(|state| chosen(&state)).unwrap_or_default();
    (found, chosen)
}

/// The values of the theme the person chose, and the accent they picked.
/// A theme that is gone gives none, which is the usual look.
pub fn picked_now() -> (Vec<Value>, Option<[u8; 3]>) {
    let (found, chosen) = all();
    let theme = found.into_iter().find(|theme| theme.id == chosen.theme);
    (
        theme.map(|theme| theme.values).unwrap_or_default(),
        chosen.accent,
    )
}

/// What the cards and the compositor are drawn with now.
pub fn worn() -> Drawn {
    let (values, accent) = picked_now();
    drawn(&values, accent)
}

/// The colour other programs are given for an accent: the nearest of the
/// few the setting has.
pub fn named(accent: Colour) -> &'static str {
    // Where a colour is on the way round, in degrees, and how much colour is in it.
    let turn = |[red, green, blue]: [u8; 3]| {
        let [red, green, blue] = [red, green, blue].map(f64::from);
        let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
        let spread = most - least;
        let sixth = match most {
            _ if spread == 0.0 => 0.0,
            most if most == red => ((green - blue) / spread).rem_euclid(6.0),
            most if most == green => (blue - red) / spread + 2.0,
            _ => (red - green) / spread + 4.0,
        };
        (sixth * 60.0, spread)
    };
    let (hue, spread) = turn([accent.0, accent.1, accent.2]);
    // A colour with almost no colour in it is the grey one.
    if spread < 24.0 {
        return "slate";
    }
    let far = |colour: [u8; 3]| {
        let apart = (turn(colour).0 - hue).abs();
        apart.min(360.0 - apart)
    };
    let coloured = NAMED.iter().filter(|(name, _)| *name != "slate");
    coloured
        .min_by(|one, other| far(one.1).total_cmp(&far(other.1)))
        .map_or("blue", |(name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("clbr-look-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn pair(name: &str, value: &str) -> Value {
        (name.to_owned(), value.to_owned())
    }

    #[test]
    fn reads_the_values_of_the_first_root_and_nothing_else() {
        let css = "/* A look. */\n@layer desktop {\n  :root {\n    /* note; with: signs */\n    --ink: #fff;\n    \
            --settle: linear(0, .5,\n      1);\n    color-scheme: dark;\n  }\n  body { --ink: red; }\n}\n:root { --late: 1px; }";
        assert_eq!(
            values(css),
            [pair("--ink", "#fff"), pair("--settle", "linear(0, .5, 1)")]
        );
        assert!(values("body { color: red }").is_empty());
        // The desktop's own look gives the names a theme can change.
        let own = values(BASE);
        for name in [
            "--ground",
            "--ink",
            "--accent",
            "--glint",
            "--round",
            "--round-panel",
            "--text",
            "--glass",
        ] {
            assert!(own.iter().any(|(each, _)| each == name), "{name}");
        }
    }

    #[test]
    fn a_theme_gives_values_and_can_load_nothing() {
        let known = values(BASE);
        for value in [
            "#ff2bd6",
            "0px",
            "\"Geist Mono\", monospace",
            "color-mix(in oklab, var(--ink) 8%, transparent)",
            "0 0 .9rem rgb(255 43 214 / .75)",
            "linear-gradient(180deg, rgb(255 255 255 / .07), transparent), var(--glass-tint)",
        ] {
            assert!(safe(&known, "--glass", value), "{value}");
        }
        for value in [
            "url(https://example.com/x.png)",
            "URL(x)",
            "image-set(\"a.png\" 1x)",
            "red; } body { display: none",
            "red !important",
            "element(#id)",
            "\\75rl(x)",
            "paint(worklet)",
            "attr(title)",
            "env(safe-area-inset-top)",
        ] {
            assert!(!safe(&known, "--glass", value), "{value}");
        }
        // Only the names the desktop's look has. One an app or the desktop sets for itself is not a theme's.
        assert!(!safe(&known, "--under", "0px"));
        assert!(!safe(&known, "--Ink", "#fff"));
        assert!(!safe(&known, "color", "red"));
        let read = theme(
            &known,
            "night-city",
            "/* Neon lines,\n   square corners. */\n:root { --round: 0px; --accent: url(x); --mine: 1; }",
            true,
        );
        assert_eq!(
            (read.name.as_str(), read.about.as_str()),
            ("Night City", "Neon lines, square corners.")
        );
        assert_eq!(read.values, [pair("--round", "0px")]);
    }

    #[test]
    fn lists_themes_from_both_folders_with_the_usual_one_first() {
        let root = folder("lists");
        let (ours, theirs) = (root.join("ours"), root.join("theirs"));
        for folder in [&ours, &theirs, &ours.join("inner.css")] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(ours.join("flat.css"), ":root { --round: 2px; }").unwrap();
        fs::write(ours.join("cyberpunk.css"), ":root { --round: 0px; }").unwrap();
        fs::write(ours.join("notes.txt"), ":root { --round: 9px; }").unwrap();
        fs::write(ours.join("Bad Name.css"), ":root { --round: 9px; }").unwrap();
        fs::write(theirs.join("flat.css"), ":root { --round: 4px; }").unwrap();
        fs::write(theirs.join("mine.css"), ":root { --round: 5px; }").unwrap();
        let found = themes(&ours, Some(&theirs));
        let listed: Vec<_> = found
            .iter()
            .map(|theme| (theme.id.as_str(), theme.own))
            .collect();
        assert_eq!(
            listed,
            [
                ("sheer", false),
                ("cyberpunk", false),
                ("flat", true),
                ("mine", true)
            ]
        );
        assert_eq!(found[2].values, [pair("--round", "4px")]);
        // With no folders there is still the usual look.
        assert_eq!(themes(&root.join("none"), None).len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_theme_that_comes_with_the_desktop_is_taken_whole() {
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join(OURS);
        let known = values(BASE);
        let found = themes(&ours, None);
        let ids: Vec<_> = found.iter().map(|theme| theme.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "sheer",
                "charcoal",
                "cyberpunk",
                "flat",
                "monochrome",
                "monokai",
                "tokyo-night"
            ]
        );
        for theme in &found {
            let css = fs::read_to_string(ours.join(format!("{}.css", theme.id))).unwrap();
            // Nothing a theme of the desktop's own gives is left out.
            assert_eq!(theme.values, values(&css), "{}", theme.id);
            assert!(!theme.about.is_empty(), "{}", theme.id);
            // The cards and the compositor can read its colours and corners.
            let drawn = drawn(&theme.values, None);
            for name in ["--ground", "--ink", "--accent", "--on-accent"] {
                let mut all = known.clone();
                all.extend(theme.values.iter().cloned());
                let plain = resolved(&all, name).as_deref().and_then(colour);
                assert!(plain.is_some(), "{} {name}", theme.id);
            }
            assert!(drawn.panel <= 12.0, "{}", theme.id);
            // Only the desktop's own look has glass, so only under it anything is blurred.
            assert_eq!(drawn.glass, theme.id == "sheer", "{}", theme.id);
        }
        assert!(found[0].values.is_empty());
    }

    #[test]
    fn shipped_themes_keep_text_legible_on_solid_surfaces() {
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join(OURS);
        for theme in themes(&ours, None) {
            let look = drawn(&theme.values, None);
            let light = |Colour(r, g, b, _)| bright([r, g, b]) + 0.05;
            for (ink, paper) in [(look.ink, look.ground), (look.on_accent, look.accent)] {
                let (a, b) = (light(ink), light(paper));
                let contrast = a.max(b) / a.min(b);
                assert!(contrast >= 4.5, "{} {ink:?} on {paper:?}", theme.id);
            }
        }
    }

    #[test]
    fn keeps_the_choice_and_reads_it_back() {
        let state = folder("keeps").join("deep/look");
        assert_eq!(chosen(&state), Chosen::default());
        let picked = Chosen {
            theme: "flat".to_owned(),
            accent: Some([0x75, 0xec, 0x9c]),
        };
        keep(&state, &picked).unwrap();
        assert_eq!(
            fs::read_to_string(&state).unwrap(),
            "theme flat\naccent #75ec9c\n"
        );
        assert_eq!(chosen(&state), picked);
        keep(
            &state,
            &Chosen {
                theme: "flat".to_owned(),
                accent: None,
            },
        )
        .unwrap();
        assert_eq!(chosen(&state).accent, None);
        fs::write(&state, "accent red\nnonsense\n").unwrap();
        assert_eq!(chosen(&state), Chosen::default());
        assert_eq!(hex("#75ec9c"), Some([0x75, 0xec, 0x9c]));
        for wrong in ["75ec9c", "#75ec9", "#75ec9cff", "#gggggg", "red", "#ééé"] {
            assert_eq!(hex(wrong), None, "{wrong}");
        }
        fs::remove_dir_all(state.parent().unwrap().parent().unwrap()).unwrap();
    }

    #[test]
    fn writes_what_a_theme_and_an_accent_add_to_the_look() {
        let theme = [pair("--round", "0px"), pair("--accent", "#ff2bd6")];
        let sheet = sheet(&theme, Some([0x75, 0xec, 0x9c]));
        assert!(sheet.starts_with(
            "@layer desktop {\n  :root {\n    --round: 0px;\n    --accent: #ff2bd6;\n"
        ));
        // The picked colour comes after the theme's own, so it is the one that counts.
        assert!(sheet.ends_with("    --on-accent: #14101a;\n    --accent: #75ec9c;\n  }\n}\n"));
        let dark = picked([0x20, 0x30, 0x90]);
        assert_eq!(resolved(&dark, "--knob-on").as_deref(), Some("#ffffff"));
        assert_eq!(over([0x20, 0x30, 0x90]), "#ffffff");
        assert_eq!(
            super::sheet(&[], None),
            "@layer desktop {\n  :root {\n  }\n}\n"
        );
    }

    #[test]
    fn native_tokens_and_web_tokens_agree() {
        let known = values(BASE);
        let css = ":root { --flame: hsl(210 100% 50%); --round-panel: calc(2px + 2px);
            --round: .5rem; --ink: #fff; --accent: var(--flame); --raised: hsl(210 100% 50%); }";
        let values = theme(&known, "custom", css, true).values;
        let native = drawn(&values, None);
        assert_eq!(native.panel, 12.0);
        assert_eq!(native.round, 9.0);
        assert_eq!(native.accent, drawn(&[], None).accent);
        let page = sheet(&values, None);
        assert!(page.contains("--round-panel: 12px"));
        assert!(page.contains("--accent: #f4553a"));
        assert!(page.contains("--raised: hsl("));
        assert_eq!(over([91, 157, 255]), "#14101a");
        assert_eq!(over([244, 85, 58]), "#14101a");
    }

    #[test]
    fn works_out_plain_values_for_what_is_not_a_page() {
        assert_eq!(colour("#f4553a"), Some(Colour(0xf4, 0x55, 0x3a, 1.0)));
        assert_eq!(colour("#fff"), Some(Colour(255, 255, 255, 1.0)));
        assert_eq!(
            colour("#00000080").map(|colour| colour.hex()),
            Some("00000080".to_owned())
        );
        assert_eq!(
            colour("rgb(235 235 245 / .56)"),
            Some(Colour(235, 235, 245, 0.56))
        );
        assert_eq!(colour("rgba(1, 2, 3, 50%)"), Some(Colour(1, 2, 3, 0.5)));
        assert_eq!(colour("color-mix(in oklab, red 5%, blue)"), None);
        assert_eq!(
            (
                size("12px"),
                size(".75rem"),
                size("0"),
                size("2em"),
                size("-1px")
            ),
            (Some(12.0), Some(13.5), Some(0.0), None, None)
        );
        let values = [
            pair("--flame", "#f4553a"),
            pair("--accent", "var(--flame)"),
            pair("--a", "var(--b)"),
            pair("--b", "var(--a)"),
            pair("--spare", "var(--none, 4px)"),
        ];
        assert_eq!(resolved(&values, "--accent").as_deref(), Some("#f4553a"));
        assert_eq!(resolved(&values, "--spare").as_deref(), Some("4px"));
        assert_eq!(resolved(&values, "--a"), None);
        // With no theme, the cards are drawn as the desktop's own look says.
        let usual = drawn(&[], None);
        assert_eq!(
            (usual.accent, usual.ink),
            (Colour(0xf4, 0x55, 0x3a, 1.0), Colour(0xec, 0xec, 0xf0, 1.0))
        );
        assert_eq!(
            (
                usual.round,
                usual.large,
                usual.panel,
                usual.shade,
                usual.glass
            ),
            (6.0, 9.0, 12.0, true, true)
        );
        let flat = drawn(
            &[
                pair("--round-panel", "2px"),
                pair("--glass-shade", "none"),
                pair("--glass-blur", "0px"),
                pair("--ink", "color-mix(in oklab, red, blue)"),
            ],
            Some([0x75, 0xec, 0x9c]),
        );
        assert_eq!(
            (flat.panel, flat.shade, flat.glass, flat.accent),
            (2.0, false, false, Colour(0x75, 0xec, 0x9c, 1.0))
        );
        // A value that cannot be read here stays as the desktop has it.
        assert_eq!(flat.ink, usual.ink);
        assert_eq!(flat.on_accent, Colour(0x14, 0x10, 0x1a, 1.0));
    }

    #[test]
    fn names_the_nearest_colour_other_programs_know() {
        assert_eq!(named(Colour(0xf4, 0x55, 0x3a, 1.0)), "orange");
        assert_eq!(named(Colour(0xe6, 0x2d, 0x42, 1.0)), "red");
        assert_eq!(named(Colour(0xff, 0x2b, 0xd6, 1.0)), "pink");
        assert_eq!(named(Colour(0x75, 0xec, 0x9c, 1.0)), "green");
        assert_eq!(named(Colour(0xf4, 0xf4, 0xf4, 1.0)), "slate");
        assert_eq!(named(Colour(0x35, 0x84, 0xe4, 1.0)), "blue");
    }
}
