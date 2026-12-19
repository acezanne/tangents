//! `--screenshot-staff <file.mid> <out.png> [--light] [--size WxH] [--json <out.json>]`: the
//! staff spike's only way in. Transcribes the file and draws a window holding only the staff
//! view offscreen (iced's headless renderer, as `look` does: nothing on screen, no devices, no
//! data folder), then writes the picture (and, asked, the score as JSON).

use super::StaffView;
use crate::ui::theme::{self, Palette};
use iced::advanced::renderer::{Headless, Style};
use iced::widget::canvas;
use iced::{Element, Length, Pixels, Renderer, Size, Theme, mouse};
use iced_runtime::user_interface::{Cache, UserInterface};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: tangents --screenshot-staff <file.mid> <out.png> [--light] [--size WxH] [--json <out.json>]";

pub fn run(args: &[String]) -> ExitCode {
    match shoot(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tangents --screenshot-staff: {e}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug, PartialEq)]
struct Args {
    midi: PathBuf,
    out: PathBuf,
    light: bool,
    size: (f32, f32),
    json: Option<PathBuf>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut it = args.iter();
    let midi = it.next().ok_or(USAGE)?.into();
    let out = it.next().ok_or(USAGE)?.into();
    let mut a = Args { midi, out, light: false, size: (1440.0, 900.0), json: None };
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--light" => a.light = true,
            "--size" => {
                let s = it.next().ok_or(USAGE)?;
                let (w, h) = s.split_once('x').ok_or(USAGE)?;
                a.size = (w.parse().map_err(|_| USAGE)?, h.parse().map_err(|_| USAGE)?);
            }
            "--json" => a.json = Some(it.next().ok_or(USAGE)?.into()),
            _ => return Err(USAGE.into()),
        }
    }
    Ok(a)
}

/// Runs a future that waits on nothing outside (the headless renderer's setup).
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

fn shoot(args: &[String]) -> Result<(), String> {
    let a = parse(args)?;
    let bytes = std::fs::read(&a.midi).map_err(|e| format!("{}: {e}", a.midi.display()))?;
    let score = crate::notation::from_midi(&bytes)?;
    if let Some(j) = &a.json {
        let text = serde_json::to_string_pretty(&score).map_err(|e| e.to_string())?;
        std::fs::write(j, text).map_err(|e| format!("{}: {e}", j.display()))?;
    }
    theme::install(if a.light { Palette::LIGHT } else { Palette::DARK });
    let _ = super::glyphs::font();
    let title = a.midi.file_stem().and_then(|s| s.to_str()).unwrap_or("piece").to_lowercase();
    let view = StaffView::new(score, title);
    let mut renderer = block_on(<Renderer as Headless>::new(iced::Font::DEFAULT, Pixels(16.0), None)).ok_or("no GPU for offscreen drawing")?;
    let size = Size::new(a.size.0, a.size.1);
    let scale = 2.0;
    let iced_theme: Theme = theme::theme();
    {
        let element: Element<'_, (), Theme, Renderer> = canvas(&view).width(Length::Fill).height(Length::Fill).into();
        let mut ui = UserInterface::build(element, size, Cache::default(), &mut renderer);
        ui.draw(&mut renderer, &iced_theme, &Style { text_color: theme::text() }, mouse::Cursor::Unavailable);
    }
    let (w, h) = ((size.width * scale).round() as u32, (size.height * scale).round() as u32);
    let rgba = Headless::screenshot(&mut renderer, Size::new(w, h), scale, theme::background());
    save(&a.out, w, h, rgba)
}

fn save(path: &Path, w: u32, h: u32, rgba: Vec<u8>) -> Result<(), String> {
    let img = image::RgbaImage::from_raw(w, h, rgba).ok_or("the picture's size does not match its pixels")?;
    img.save(path).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("screenshot: {} ({w}x{h} px)", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arguments_read() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let a = parse(&s(&["a.mid", "b.png", "--light", "--size", "960x640"])).expect("parses");
        assert_eq!(a, Args { midi: "a.mid".into(), out: "b.png".into(), light: true, size: (960.0, 640.0), json: None });
        assert!(parse(&s(&["a.mid"])).is_err());
        assert!(parse(&s(&["a.mid", "b.png", "--size", "big"])).is_err());
    }
}
