use super::*;
use crate::model::grid::CYCLE;

const EIGHTH: Grid = Grid { den: 8, triplet: false };

type Heard = Arc<Mutex<Vec<(bool, u8)>>>;

/// An engine on A minor's lines round middle C, and what it sent: (on, pitch).
fn jam(repeat: Option<Grid>) -> (Arc<Jam>, Heard) {
    let heard: Heard = Arc::default();
    let h = Arc::clone(&heard);
    let out: Out = Arc::new(move |m| h.lock().unwrap().push((m[0] & 0xf0 == 0x90, m[1])));
    let j = Jam::new(out, Arc::new(|| {}));
    j.tune(Tuning { inst: Some((1, 1)), pitches: vec![57, 59, 60, 62, 64], repeat });
    (j, heard)
}

/// The notes sounding after all that was sent.
fn sounding(h: &Heard) -> Vec<u8> {
    let mut on = Vec::new();
    for &(start, p) in h.lock().unwrap().iter() {
        on.retain(|x| *x != p);
        if start {
            on.push(p);
        }
    }
    on
}

fn playing(j: &Jam, at: Instant, song: f64, epoch: u64) -> Clock {
    let k = Clock { playing: true, at, song, straight: song, lap: Some((0.0, CYCLE as f64)), epoch, ..Clock::default() };
    j.set_clock(k);
    k
}

fn after(t: Instant, k: &Clock, ticks: f64) -> Instant {
    t + Duration::from_secs_f64(ticks / k.rate)
}

#[test]
fn fingers_chord_glide_and_let_go() {
    let (j, h) = jam(None);
    j.fingers(1, &[(0, 57), (1, 60)]);
    assert_eq!(sounding(&h), [57, 60]);
    // A glide: the new one on before the old one goes.
    h.lock().unwrap().clear();
    j.fingers(1, &[(0, 59), (1, 60)]);
    assert_eq!(*h.lock().unwrap(), [(true, 59), (false, 57)]);
    // Said again (the page does, now and then): nothing happens.
    j.fingers(1, &[(0, 59), (1, 60)]);
    assert_eq!(h.lock().unwrap().len(), 2);
    // Another device on the same pitch: it sounds until both let go.
    j.fingers(2, &[(0, 60)]);
    j.fingers(1, &[]);
    assert_eq!(sounding(&h), [60]);
    j.fingers(2, &[]);
    assert!(sounding(&h).is_empty());
    // A pitch that is no line of the instrument's.
    j.fingers(1, &[(0, 58)]);
    assert!(sounding(&h).is_empty());
    // Another instrument: what is held ends.
    j.fingers(1, &[(0, 57)]);
    j.tune(Tuning { inst: Some((2, 2)), pitches: vec![57], repeat: None });
    assert_eq!(h.lock().unwrap().last(), Some(&(false, 57)));
}

#[test]
fn a_held_note_repeats_on_the_songs_lines_and_is_written_down_there() {
    let (j, h) = jam(Some(EIGHTH));
    let t = Instant::now();
    let k = playing(&j, t, 100.0, 1);
    j.fingers_at(1, &[(0, 57)], t);
    let step = CYCLE as f64 / 8.0;
    let mut c = j.core();
    // Up to just past the bar's end, a little late each time.
    for n in 1..=8 {
        c.strike_due(after(t, &k, step * f64::from(n) - 100.0 + 7.0), &j.out);
    }
    drop(c);
    j.fingers_at(1, &[], after(t, &k, CYCLE as f64 + 50.0));
    let log = j.log().notes;
    let starts: Vec<f64> = log.iter().skip(1).map(|n| n.from).collect();
    assert_eq!(starts, (1..=8).map(|n| step * f64::from(n)).collect::<Vec<_>>(), "on the lines, not where they were struck");
    assert_eq!(log.last().map(|n| n.song), Some(0.0), "the song went round");
    assert!(log.iter().all(|n| n.to.is_some()));
    assert_eq!(h.lock().unwrap().iter().filter(|x| x.0).count(), 9);
    assert!(sounding(&h).is_empty());
    // Just before a line: that line is the press, not struck again at once.
    j.fingers_at(1, &[(0, 60)], after(t, &k, 2.0 * step - 100.0 - 20.0));
    let mut c = j.core();
    let was = h.lock().unwrap().len();
    c.strike_due(after(t, &k, 2.0 * step - 100.0 + 5.0), &j.out);
    assert_eq!(h.lock().unwrap().len(), was);
}

#[test]
fn stopped_it_repeats_from_the_press_and_writes_nothing() {
    let (j, h) = jam(Some(EIGHTH));
    let t = Instant::now();
    j.set_clock(Clock { at: t, ..Clock::default() });
    let k = j.clock();
    let press = after(t, &k, 333.0);
    j.fingers_at(1, &[(0, 57)], press);
    let step = CYCLE as f64 / 8.0;
    let mut c = j.core();
    c.strike_due(after(press, &k, step - 5.0), &j.out);
    assert_eq!(h.lock().unwrap().len(), 1);
    c.strike_due(after(press, &k, step + 5.0), &j.out);
    assert_eq!(h.lock().unwrap().len(), 3, "off and on again");
    drop(c);
    assert!(j.log().notes.is_empty());
}

#[test]
fn a_new_start_empties_the_log_at_its_first_note_and_a_closed_log_keeps_it() {
    let (j, _) = jam(None);
    let t = Instant::now();
    let k = playing(&j, t, 0.0, 1);
    j.fingers_at(1, &[(0, 57)], t);
    // Stopped with the note held: it ends in the log, which stays.
    j.set_clock(Clock { playing: false, at: after(t, &k, 500.0), epoch: 2, ..k });
    let log = j.log();
    assert_eq!(log.notes.len(), 1);
    assert!(log.notes[0].to.is_some() && !log.live);
    let t = Instant::now();
    playing(&j, t, 0.0, 3);
    assert_eq!(j.log().notes.len(), 1, "still there to pick from");
    j.fingers_at(1, &[(0, 60)], t);
    let log = j.log();
    assert_eq!(log.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), [60]);
    // Closed (a loop from it is tried): what is played now is heard, not written.
    j.open_log(false);
    j.fingers_at(1, &[(0, 60), (1, 64)], t);
    assert_eq!(j.log().notes.len(), 1);
    j.open_log(true);
    assert!(j.log().notes.is_empty());
}

#[test]
fn only_what_the_canvas_offers_is_taken() {
    let p = |s: &str| parse(&serde_json::from_str(s).unwrap());
    assert_eq!(p(r#"{"a":"repeat","v":"1/8t"}"#), Some(JamAsk::Repeat(Some(Grid { den: 8, triplet: true }))));
    assert_eq!(p(r#"{"a":"repeat","v":null}"#), Some(JamAsk::Repeat(None)));
    assert_eq!(p(r#"{"a":"pick","v":[3840,7680]}"#), Some(JamAsk::Pick(3840, 7680)));
    for bad in [r#"{"a":"repeat","v":"1/67"}"#, r#"{"a":"quant","v":8}"#, r#"{"a":"pick","v":[1]}"#, r#"{"a":"open"}"#, r#"{"v":1}"#] {
        assert_eq!(p(bad), None, "{bad}");
    }
    let h = |s: &str| held(&serde_json::from_str(s).unwrap());
    assert_eq!(h(r#"{"a":"play","v":[[0,57],[1,200],["x",3],[2,60]]}"#), Some(vec![(0, 57), (2, 60)]));
    let many: Vec<_> = (0..40).map(|i| serde_json::json!([i, 57])).collect();
    assert!(held(&serde_json::json!({"a": "play", "v": many})).unwrap().len() <= MAX_FINGERS);
}
