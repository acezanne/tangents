//! The segmented groups' and actions' measures, in the typography the thread starts with and in
//! the default one (satoshi where its files are, else the system's typeface).

use super::*;
use crate::look::Look;
use iced::advanced::widget::{Id, Operation};
use iced::{Rectangle, Size};

/// Every container's place, and every text's.
#[derive(Default)]
struct Boxes(Vec<Rectangle>, Vec<Rectangle>);

impl Operation for Boxes {
    fn traverse(&mut self, f: &mut dyn FnMut(&mut dyn Operation)) {
        f(self);
    }
    fn container(&mut self, _: Option<&Id>, r: Rectangle) {
        self.0.push(r);
    }
    fn text(&mut self, _: Option<&Id>, r: Rectangle, _: &str) {
        self.1.push(r);
    }
}

fn measured(l: &mut Look, e: Element<'_, ()>) -> Boxes {
    let mut b = Boxes::default();
    let e: Element<'_, ()> = container(e).align_left(Length::Fill).into();
    l.operate_on(e, Size::new(600.0, 100.0), &mut b);
    b
}

fn options(words: &[&str]) -> Vec<(String, bool, Option<()>)> {
    words.iter().enumerate().map(|(i, w)| ((*w).to_string(), i == 1, Some(()))).collect()
}

#[test]
fn a_groups_words_are_centred_evenly_apart_and_as_high_as_an_action() {
    let Ok(mut l) = Look::new(crate::app::Tangents::boot_welcome(None)) else { return };
    for words in [&["root", "1st", "2nd"][..], &["poly", "mono"], &["tg-synth", "tg-mid", "tg-piano"], &["keyboard", "staff", "tabs"]] {
        // (Asked for with less room than the least.)
        for asked in [[1.5, 5.5], [2.0, 6.0], [2.0, 9.0], [2.0, 4.0]] {
            let pad = option_pad(asked);
            let tipped = options(words).into_iter().map(|(a, b, c)| (a, b, c, String::new())).collect();
            for e in [group_padded(options(words), asked), group_tipped(tipped, asked, &[words.len()])] {
                let b = measured(&mut l, e);
                let frame = b.0.iter().copied().find(|r| r.width < 600.0).expect("the capsule");
                assert_eq!(b.1.len(), words.len());
                assert!((b.1[0].x - frame.x - 1.0 - pad[1]).abs() < 0.6, "{words:?}: {:?} in {frame:?}", b.1[0]);
                let last = b.1[words.len() - 1];
                assert!((frame.x + frame.width - last.x - last.width - 1.0 - pad[1]).abs() < 0.6, "{words:?}: the same at the end");
                for w in b.1.windows(2) {
                    assert!((w[1].x - w[0].x - w[0].width - 2.0 * pad[1] - 1.0).abs() < 0.6, "{words:?}: {w:?}");
                }
                for t in &b.1 {
                    assert!((t.center_y() - frame.center_y()).abs() < 0.3, "{words:?}: {t:?} in {frame:?}");
                }
                // An action beside it is as high.
                let a = measured(&mut l, action("export", Some(())));
                let high = a.1[0].height + 2.0 * ACTION_PAD[0];
                assert!((high - frame.height).abs() < 0.3, "{high} {frame:?}");
                // What it is taken to be before it is drawn holds it.
                assert!(group_width(words, asked[1]) >= frame.width - 1.0, "{words:?}: {} for {}", group_width(words, asked[1]), frame.width);
            }
        }
    }
}
