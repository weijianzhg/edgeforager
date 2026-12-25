//! Mo from src/assets/mo-solo.png, drawn with two pixels per
//! terminal cell. No image protocol, cursor movement or external asset needed.
use super::{ACCENT, GOLD, RESET};
use anstream::{AutoStream, ColorChoice, eprintln};
use std::io::{self, IsTerminal};

const PORTRAIT: [&[u8; 12]; 10] = [
    b"    vvv     ",
    b"   vl wv    ",
    b"    vwl     ",
    b"  vlwwwwwv  ",
    b" vlww.ww.wv ",
    b"vlwww.ww.wwv",
    b"vlwwwwwwwwwv",
    b" vlwp.ww.pv ",
    b"  vlww..wv  ",
    b"    vvvv    ",
];

fn color(pixel: u8) -> u8 {
    match pixel {
        b'v' => 99,  // violet outline
        b'l' => 183, // lilac
        b'w' => 231,
        b'p' => 218,
        b'.' => 17,
        _ => unreachable!(),
    }
}

fn rows() -> impl Iterator<Item = String> {
    PORTRAIT.as_chunks::<2>().0.iter().map(|[top, bottom]| {
        use std::fmt::Write;
        let mut line = String::new();
        for (&a, &b) in top.iter().zip(bottom.iter()) {
            match (a, b) {
                (b' ', b' ') => line.push(' '),
                (b' ', b) => write!(line, "\x1b[38;5;{}m▄{RESET}", color(b)).unwrap(),
                (a, b' ') => write!(line, "\x1b[38;5;{}m▀{RESET}", color(a)).unwrap(),
                (a, b) => {
                    write!(line, "\x1b[38;5;{};48;5;{}m▀{RESET}", color(a), color(b)).unwrap()
                }
            }
        }
        line
    })
}

pub(super) fn welcome() {
    let title = format!("{ACCENT}EdgeForager{RESET}  /  Private analyst");
    let greeting = format!("Hi, I’m {GOLD}Mo{RESET}, your scout.");
    let stderr = io::stderr();
    let rich_color = std::env::var("TERM").is_ok_and(|s| s.contains("256color"))
        || std::env::var("COLORTERM").is_ok_and(|s| matches!(s.as_str(), "truecolor" | "24bit"));
    if io::stdin().is_terminal()
        && stderr.is_terminal()
        && rich_color
        && AutoStream::choice(&stderr) != ColorChoice::Never
    {
        eprintln!();
        for (i, line) in rows().enumerate() {
            let caption = match i {
                0 => &title,
                1 => &greeting,
                3 => "Enter   Accept the default",
                4 => "q       Quit without saving",
                _ => "",
            };
            eprintln!("  {line}   {caption}");
        }
        eprintln!();
    } else {
        eprintln!("\n  {title}\n  {greeting} Let’s set up your watch together.");
        eprintln!("  Press Enter for the default or q to quit without saving.\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_renders_every_pixel_and_resets_before_captions() {
        assert_eq!(rows().count(), 5);
        for line in rows() {
            assert_eq!(
                line.chars()
                    .filter(|c| matches!(c, ' ' | '▀' | '▄'))
                    .count(),
                12
            );
            assert!(line.trim_end().ends_with(RESET));
        }
    }
}
