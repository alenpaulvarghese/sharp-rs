//! SVG is text, so random bytes almost never parse. Two input modes:
//!
//! - data starting with `<` is used as the SVG itself (mutated by libFuzzer, helped
//!   by `svg.dict`), so the committed SVG seeds work as a corpus;
//! - anything else drives a small grammar (elements, attributes, path data,
//!   transforms, filters, entities, edge-case numbers) that always yields
//!   plausible SVG with hostile values.
//!
//! libvips renders SVG through librsvg (Rust) and libxml2, neither of which is
//! instrumented here, so as with `decode_bytes` the checks are on our wrapper:
//! no panic or hang, `limit_input_pixels` honoured, and an output that has
//! exactly the requested size for `Fill`, `Cover` and `Contain`.
#![no_main]

use arbitrary::Unstructured;
use libfuzzer_sys::fuzz_target;
use sharp_rs::{Fit, Sharp, SharpError};
use sharp_rs_fuzz::headers;
use std::sync::OnceLock;

const LIMIT: u64 = 1 << 22;
const MAX_INPUT: usize = 64 * 1024;

/// Tokens from `svg.dict`, unescaped.
fn tokens() -> &'static [String] {
    static TOKENS: OnceLock<Vec<String>> = OnceLock::new();
    TOKENS.get_or_init(|| {
        include_str!("../svg.dict")
            .lines()
            .filter_map(|line| {
                let inner = line.trim().strip_prefix('"')?.strip_suffix('"')?;
                let mut out = String::new();
                let mut chars = inner.chars();
                while let Some(c) = chars.next() {
                    if c != '\\' {
                        out.push(c);
                        continue;
                    }
                    match chars.next()? {
                        'n' => out.push('\n'),
                        'x' => {
                            let hex: String = chars.by_ref().take(2).collect();
                            out.push(u8::from_str_radix(&hex, 16).ok()? as char);
                        }
                        other => out.push(other),
                    }
                }
                Some(out)
            })
            .collect()
    })
}

const NUMBERS: &[&str] = &[
    "0",
    "-1",
    "1",
    "0.5",
    "10",
    "100",
    "1e-9",
    "1e9",
    "1e38",
    "1e308",
    "1e309",
    "nan",
    "inf",
    "-inf",
    "99999999999",
    "2147483648",
    "32768",
    "65536",
    "1.5.5",
    "--1",
    ".",
    "",
    "50%",
    "1e",
];
const UNITS: &[&str] = &["", "", "", "px", "pt", "mm", "cm", "in", "em", "ex", "%"];
const ELEMENTS: &[&str] = &[
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "path",
    "g",
    "defs",
    "use",
    "symbol",
    "marker",
    "pattern",
    "mask",
    "clipPath",
    "linearGradient",
    "radialGradient",
    "stop",
    "filter",
    "feGaussianBlur",
    "feOffset",
    "feColorMatrix",
    "feTurbulence",
    "feMorphology",
    "feComposite",
    "feFlood",
    "feMerge",
    "feImage",
    "image",
    "text",
    "tspan",
    "style",
    "switch",
    "a",
];
const ATTRIBUTES: &[&str] = &[
    "x",
    "y",
    "width",
    "height",
    "r",
    "rx",
    "ry",
    "cx",
    "cy",
    "x1",
    "y1",
    "x2",
    "y2",
    "offset",
    "stroke-width",
    "stroke-dasharray",
    "stroke-dashoffset",
    "opacity",
    "stdDeviation",
    "baseFrequency",
    "numOctaves",
    "radius",
    "font-size",
    "markerWidth",
    "refX",
    "k1",
];
const PAINTS: &[&str] = &[
    "red",
    "#fff",
    "#12345",
    "rgb(1,2,3)",
    "none",
    "currentColor",
    "url(#a)",
    "url(#b) red",
    "url(#missing)",
];

struct Gen<'a, 'b> {
    u: &'a mut Unstructured<'b>,
    out: String,
}

impl Gen<'_, '_> {
    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        *self.u.choose(items).unwrap_or(&items[0])
    }

    fn number(&mut self) -> String {
        match self.u.int_in_range(0..=3).unwrap_or(0) {
            0 => self.pick(NUMBERS).to_string(),
            1 => format!(
                "{}{}",
                self.u.int_in_range(-300..=3000).unwrap_or(1),
                self.pick(UNITS)
            ),
            2 => format!(
                "{}.{}",
                self.u.int_in_range(0..=99).unwrap_or(0),
                self.u.int_in_range(0..=999).unwrap_or(0)
            ),
            _ => self.pick(NUMBERS).to_string(),
        }
    }

    /// `count` numbers separated by spaces.
    fn numbers(&mut self, count: usize) -> String {
        (0..count)
            .map(|_| self.number())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn token(&mut self) -> String {
        let tokens = tokens();
        tokens[self.u.int_in_range(0..=tokens.len() - 1).unwrap_or(0)].clone()
    }

    fn path_data(&mut self) -> String {
        let mut d = String::new();
        for _ in 0..self.u.int_in_range(1..=8).unwrap_or(1) {
            let command = self.pick(&[
                'M', 'm', 'L', 'l', 'H', 'h', 'V', 'v', 'C', 'c', 'S', 's', 'Q', 'q', 'T', 't',
                'A', 'a', 'Z', 'z',
            ]);
            d.push(command);
            let count = match command.to_ascii_uppercase() {
                'Z' => 0,
                'H' | 'V' => 1,
                'M' | 'L' | 'T' => 2,
                'S' | 'Q' => 4,
                'C' => 6,
                _ => 7,
            };
            for _ in 0..count {
                d.push(' ');
                let n = self.number();
                d.push_str(&n);
            }
        }
        d
    }

    fn transform(&mut self) -> String {
        match self.u.int_in_range(0..=5).unwrap_or(0) {
            0 => format!("matrix({})", self.numbers(6)),
            1 => format!("scale({})", self.numbers(1)),
            2 => format!("rotate({})", self.numbers(3)),
            3 => format!("skewX({})", self.numbers(1)),
            4 => format!("translate({})", self.numbers(2)),
            _ => format!("scale({}) rotate({})", self.numbers(2), self.numbers(1)),
        }
    }

    fn attributes(&mut self) {
        for _ in 0..self.u.int_in_range(0..=5).unwrap_or(0) {
            let (name, value) = match self.u.int_in_range(0..=7).unwrap_or(0) {
                0 => ("fill".to_string(), self.pick(PAINTS).to_string()),
                1 => ("stroke".to_string(), self.pick(PAINTS).to_string()),
                2 => ("d".to_string(), self.path_data()),
                3 => ("transform".to_string(), self.transform()),
                4 => ("id".to_string(), self.pick(&["a", "b", "c"]).to_string()),
                5 => (
                    "href".to_string(),
                    format!("#{}", self.pick(&["a", "b", "c"])),
                ),
                6 => ("filter".to_string(), "url(#a)".to_string()),
                _ => (self.pick(ATTRIBUTES).to_string(), self.number()),
            };
            self.out.push_str(&format!(" {name}=\"{value}\""));
        }
    }

    fn element(&mut self, depth: u32) {
        if self.out.len() > MAX_INPUT / 2 {
            return;
        }
        if self.u.ratio(1, 12).unwrap_or(false) {
            let token = self.token();
            self.out.push_str(&token);
            return;
        }
        let name = self.pick(ELEMENTS);
        self.out.push('<');
        self.out.push_str(name);
        self.attributes();
        if depth == 0 || self.u.ratio(1, 3).unwrap_or(true) {
            self.out.push_str("/>");
            return;
        }
        self.out.push('>');
        for _ in 0..self.u.int_in_range(0..=3).unwrap_or(0) {
            self.element(depth - 1);
        }
        self.out.push_str(&format!("</{name}>"));
    }

    fn document(&mut self) {
        if self.u.ratio(1, 6).unwrap_or(false) {
            self.out.push_str("<!DOCTYPE svg [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;\">]>");
        }
        self.out.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
        if self.u.ratio(3, 4).unwrap_or(true) {
            let n = self.number();
            self.out.push_str(&format!(" width=\"{n}\""));
        }
        if self.u.ratio(3, 4).unwrap_or(true) {
            let n = self.number();
            self.out.push_str(&format!(" height=\"{n}\""));
        }
        if self.u.ratio(2, 3).unwrap_or(true) {
            let numbers = self.numbers(4);
            self.out.push_str(&format!(" viewBox=\"{numbers}\""));
        }
        self.out.push('>');
        for _ in 0..self.u.int_in_range(0..=6).unwrap_or(2) {
            self.element(3);
        }
        self.out.push_str("</svg>");
    }
}

fn fit_from(byte: u8) -> Fit {
    [
        Fit::Cover,
        Fit::Contain,
        Fit::Fill,
        Fit::Inside,
        Fit::Outside,
    ][byte as usize % 5]
}

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_INPUT {
        return;
    }
    let mut u = Unstructured::new(data);
    let svg: Vec<u8> = if data.first() == Some(&b'<') {
        data.to_vec()
    } else {
        let mut generator = Gen {
            u: &mut u,
            out: String::new(),
        };
        generator.document();
        generator.out.into_bytes()
    };
    // Parameters come from what is left of the input in grammar mode, and from a
    // hash of the document in raw mode, so both are deterministic per input.
    let (width, height, fit) = if data.first() == Some(&b'<') {
        let h = data
            .iter()
            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(*b as u32));
        (1 + h % 200, 1 + (h >> 8) % 200, fit_from((h >> 16) as u8))
    } else {
        (
            u.int_in_range(1..=200u32).unwrap_or(32),
            u.int_in_range(1..=200u32).unwrap_or(32),
            fit_from(u.arbitrary::<u8>().unwrap_or(0)),
        )
    };

    let metadata = Sharp::from_bytes(svg.clone()).allow_svg().metadata();
    if let Ok(meta) = &metadata {
        assert!(
            meta.width > 0 && meta.height > 0,
            "SVG metadata with an empty size: {meta:?}"
        );
    }

    let result = Sharp::from_bytes(svg.clone())
        .allow_svg()
        .limit_input_pixels(LIMIT)
        .resize(width, height)
        .fit(fit)
        .png()
        .to_vec();

    match (&metadata, &result) {
        (Ok(meta), Err(error)) if meta.width as u64 * meta.height as u64 > LIMIT => assert!(
            matches!(
                error,
                SharpError::InputTooLarge { .. } | SharpError::InputDimensionsTooLarge { .. }
            ),
            "{}x{} is over the limit but the error is {error:?}",
            meta.width,
            meta.height
        ),
        (Ok(meta), Ok(_)) => assert!(
            meta.width as u64 * meta.height as u64 <= LIMIT,
            "an SVG of {}x{} got past a limit of {LIMIT} pixels",
            meta.width,
            meta.height
        ),
        _ => {}
    }
    if let Ok(bytes) = &result {
        let (w, h) = headers::dimensions(bytes).expect("output PNG has no readable header");
        if matches!(fit, Fit::Cover | Fit::Contain | Fit::Fill) {
            assert_eq!(
                (w, h),
                (width, height),
                "{fit:?} resize to {width}x{height} produced {w}x{h}"
            );
        }
    }
});
