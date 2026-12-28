//! The desktop's icons: the drawings of [Lucide](https://lucide.dev), which
//! come inside the desktop's own program. Any app shows one by its name,
//! as `/icons/<name>.svg`, so no app has to draw or ship its own. The pack
//! is one file, `assets/icons/lucide.tsv`, made by `tools/icons`: a name, a
//! tab, and what is drawn, to a line.

const PACK: &str = include_str!("../assets/icons/lucide.tsv");

/// How heavy a line is drawn, on the pack's grid of 24. The pack's own 2 is
/// heavier than the desktop's light type.
const WEIGHT: &str = "1.75";

/// What an icon of this name draws, if the pack has one.
fn drawn(name: &str) -> Option<&'static str> {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    if name.is_empty() || !name.bytes().all(plain) {
        return None;
    }
    let mut lines = PACK.lines();
    lines.find_map(|line| line.strip_prefix(name)?.strip_prefix('\t'))
}

/// Whether the pack has an icon of this name.
pub fn known(name: &str) -> bool {
    drawn(name).is_some()
}

/// The icon as a picture. Its lines are black, so a page shows it through
/// the look's `.icon`, which gives it the colour of the text around it.
pub fn picture(name: &str) -> Option<String> {
    let drawn = drawn(name)?;
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" \
         stroke=\"#000\" stroke-width=\"{WEIGHT}\" stroke-linecap=\"round\" \
         stroke-linejoin=\"round\">{drawn}</svg>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_is_found_by_its_whole_name() {
        assert!(known("wifi") && known("volume-2") && known("a-arrow-down"));
        // Not by the start of a longer name, and not by anything but a plain name.
        for name in [
            "wif",
            "wifi-",
            "",
            "Wifi",
            "wifi.svg",
            "../wifi",
            "wifi\t<path",
        ] {
            assert!(!known(name), "{name}");
        }
        assert!(!known("no-such-icon-here"));
    }

    #[test]
    fn a_picture_is_only_shapes() {
        let wifi = picture("wifi").unwrap();
        assert!(wifi.starts_with("<svg ") && wifi.ends_with("</svg>"));
        assert!(
            wifi.contains("stroke-width=\"1.75\"") && wifi.contains("<path d=\"M12 20h.01\"/>")
        );
        // The whole pack: nothing that runs, loads or points elsewhere.
        let (mut count, shapes) = (
            0,
            [
                "path", "circle", "rect", "line", "polyline", "polygon", "ellipse",
            ],
        );
        for line in PACK.lines() {
            let (name, drawn) = line.split_once('\t').unwrap();
            assert!(known(name), "{name}");
            for tag in drawn.split('<').skip(1) {
                let tag = tag.split([' ', '/', '>']).next().unwrap();
                assert!(shapes.contains(&tag), "{name}: {tag}");
            }
            assert!(!drawn.contains("href") && !drawn.contains("url("), "{name}");
            count += 1;
        }
        assert!(count > 2000);
    }
}
