//! The app's colour tokens as `web/src/tokens.css` declares them, read at build time: what the screenshot's fake host
//! hands a frame in `init` (the real host reads the same custom properties off the page, `PluginFrame.tsx`), and the
//! palette `plugin lint` names a variable from when a plugin writes a raw colour.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

const TOKENS_CSS: &str = include_str!("../../../../web/src/tokens.css");

/// The colour tokens of one scheme by name (without `--`), as the theme frame lists them.
pub type Colours = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitTheme {
    pub light: Colours,
    pub dark: Colours,
    pub sans: String,
    pub mono: String,
}

static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"--([a-z0-9-]+):\s*([^;]+);").unwrap_or_else(|e| unreachable!("{e}"))
});
static COMMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)/\*.*?\*/").unwrap_or_else(|e| unreachable!("{e}")));

/// The body of the top-level rule whose selector line is `selector`.
fn block<'a>(css: &'a str, selector: &str) -> &'a str {
    let head = format!("\n{selector} {{\n");
    let Some(start) = css.find(&head) else {
        return "";
    };
    let body = &css[start + head.len()..];
    body.split("\n}").next().unwrap_or("")
}

fn colours_of(body: &str) -> Colours {
    DECLARATION
        .captures_iter(body)
        .filter(|c| c[2].trim().starts_with("rgb("))
        .map(|c| (c[1].to_owned(), c[2].trim().to_owned()))
        .collect()
}

fn font(css: &str, name: &str) -> String {
    DECLARATION
        .captures_iter(css)
        .find(|c| &c[1] == name)
        .map_or_default(|c| c[2].trim().to_owned())
}

fn parse(css: &str) -> KitTheme {
    let css = COMMENT.replace_all(css, "");
    let light = colours_of(block(&css, ":root"));
    let mut dark = light.clone();
    dark.extend(colours_of(block(&css, ".dark")));
    KitTheme {
        light,
        dark,
        sans: font(&css, "font-sans"),
        mono: font(&css, "font-mono"),
    }
}

static THEME: LazyLock<KitTheme> = LazyLock::new(|| parse(TOKENS_CSS));

pub fn kit_theme() -> &'static KitTheme {
    &THEME
}

/// The `[r, g, b]` of a `#rgb`, `#rrggbb`, `rgb(r g b)` or `rgb(r, g, b)` colour; none for any other notation.
pub fn rgb_of(colour: &str) -> Option<[u8; 3]> {
    let colour = colour.trim();
    if let Some(hex) = colour.strip_prefix('#') {
        let digit = |i: usize| u8::from_str_radix(hex.get(i..=i)?, 16).ok();
        let pair = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        return match hex.len() {
            3 => Some([digit(0)? * 17, digit(1)? * 17, digit(2)? * 17]),
            6 | 8 => Some([pair(0)?, pair(2)?, pair(4)?]),
            _ => None,
        };
    }
    let spaced = colour.replace(',', " ");
    let inner = spaced
        .strip_prefix("rgba(")
        .or_else(|| spaced.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let numbers: Vec<u8> = inner
        .split(|c: char| c.is_whitespace() || c == '/')
        .filter(|part| !part.is_empty())
        .take(3)
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    <[u8; 3]>::try_from(numbers).ok()
}

/// The light-scheme token whose colour is nearest `colour`, as `--name`; none when `colour` is not a plain rgb notation.
pub fn nearest_token(colour: &str) -> Option<String> {
    let want = rgb_of(colour)?;
    let distance = |have: [u8; 3]| {
        have.iter()
            .zip(want)
            .map(|(a, b)| i32::from(*a).abs_diff(i32::from(b)).pow(2))
            .sum::<u32>()
    };
    kit_theme()
        .light
        .iter()
        .filter_map(|(name, value)| Some((name, distance(rgb_of(value)?))))
        .min_by_key(|(name, d)| (*d, name.len()))
        .map(|(name, _)| format!("--{name}"))
}
