//! Mo and the spark from src/assets/mo-solo.png, drawn with two pixels per
//! terminal cell. No image protocol, cursor movement or external asset needed.
use super::{ACCENT, GOLD, RESET};
use anstream::{AutoStream, ColorChoice, eprintln};
use std::io::{self, IsTerminal};

const PORTRAIT: [&[u8; 22]; 20] = [
    b"              ++++    ",
    b"          ++++...+#   ",
    b"      ++++.......+#   ",
    b"  ++++..www.......+#  ",
    b"  +....w..wl...*..+#  ",
    b" #+.......w........+# ",
    b" #.+...lwwwww......+# ",
    b"#:.+..lwwwwwww...y..+#",
    b"#:.+.lwww.ww.w..ywy.+#",
    b" #:.+lwww.ww.w...y..+#",
    b" #:.+llwpwwwwp..ww..+#",
    b" #:.+.llw.ww.wllw...+#",
    b"  #:.+.llw..ll....+++ ",
    b"  #:.+.lwwll..++++:#  ",
    b"  #:.+.ll..+++::::#   ",
    b"   #:.+lll+::::###    ",
    b"   #:.++++::###       ",
    b"    #:+::###          ",
    b"    #:+##             ",
    b"     ##               ",
];

fn color(pixel: u8) -> u8 {
    match pixel {
        b'+' => 122, // mint
        b'#' => 37,  // glass rim
        b':' => 61,
        b'.' => 17,
        b'w' => 231,
        b'l' => 183, // lilac
        b'y' => 221,
        b'*' => 159,
        b'p' => 218,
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
                1 => &title,
                3 => &greeting,
                4 => "Let’s set up your watch together.",
                6 => "Enter   Accept the default",
                7 => "q       Quit without saving",
                _ => "",
            };
            eprintln!("  {line}   {caption}");
        }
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
        for line in rows() {
            assert_eq!(
                line.chars()
                    .filter(|c| matches!(c, ' ' | '▀' | '▄'))
                    .count(),
                22
            );
            assert!(line.trim_end().ends_with(RESET));
        }
    }
}
