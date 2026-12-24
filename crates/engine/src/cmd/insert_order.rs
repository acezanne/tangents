//! A track's insert chain put in another order, its automation going along (tangents fork
//! addition; not upstream).
//!
//! `mix.insert_move` swaps two slots and leaves the lanes where they were: a lane addresses its
//! insert by slot (`AutoParam::Plugin { slot, .. }`), so after a swap it would drive whatever
//! effect sits in its slot now. `mix.insert_order` moves the inserts and their lanes together,
//! in one command (one undo step): `order` lists the slots as they come to be, by the slot each
//! comes from (`[1, 0, 2]`: slots 0 and 1 change places). It must be a permutation of
//! `0..order.len()` (at most [`INSERT_SLOTS`]); the slots past it stay. Lanes on the reserved
//! slots past the chain (the instrument's, variance, trim) are not touched. With `mastering`, a
//! slot, the inserts from there on (in the new order) become a master track's mastering preview
//! and the ones before it do not (see `soundcraft_mix::mastering`).

use super::{CommandSpec, bad, has_selection, tracks_required};
use crate::{Engine, Result, cmd};
use serde_json::{Value, json};
use soundcraft_model::{AutoParam, INSERT_SLOTS};

const CMD: &str = "mix.insert_order";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "mix.insert_order",
        "Reorder Inserts",
        [],
        None,
        "{track?, order: [slot…], mastering?: slot} — slot k gets the insert (and its lanes) of slot order[k]; mastering: the inserts from that slot on are the mastering preview, the others not",
        has_selection,
        insert_order
    )]
}

/// `order` read and checked: a permutation of `0..n`, n at most [`INSERT_SLOTS`].
fn order_of(p: &Value) -> Result<Vec<usize>> {
    let arr = p.get("order").and_then(Value::as_array).ok_or_else(|| bad(CMD, "`order` must be an array of slots"))?;
    let order: Vec<usize> = arr.iter().map(|v| v.as_u64().and_then(|n| usize::try_from(n).ok())).collect::<Option<_>>().ok_or_else(|| bad(CMD, "`order` holds slot numbers"))?;
    if order.len() > INSERT_SLOTS {
        return Err(bad(CMD, "more slots than a track has"));
    }
    let mut seen = vec![false; order.len()];
    for &s in &order {
        match seen.get_mut(s) {
            Some(x) if !*x => *x = true,
            _ => return Err(bad(CMD, "`order` must name each slot once")),
        }
    }
    Ok(order)
}

fn insert_order(e: &mut Engine, p: &Value) -> Result<Value> {
    let t = tracks_required(e, CMD, p)?.first().copied().ok_or_else(|| bad(CMD, "no track"))?;
    let order = order_of(p)?;
    let mastering = p.get("mastering").map(|v| v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| bad(CMD, "`mastering` is a slot"))).transpose()?;
    let s = e.session_mut();
    let tr = s.track_mut(t).ok_or_else(|| bad(CMD, "no track"))?;
    if tr.mixer.inserts.len() < order.len() {
        return Err(bad(CMD, "more slots than the track has"));
    }
    let old: Vec<_> = tr.mixer.inserts.iter().take(order.len()).cloned().collect();
    for (k, from) in order.iter().enumerate() {
        if let (Some(dst), Some(src)) = (tr.mixer.inserts.get_mut(k), old.get(*from)) {
            dst.clone_from(src);
        }
    }
    // Where each old slot went.
    let mut to = vec![0usize; order.len()];
    for (k, from) in order.iter().enumerate() {
        if let Some(x) = to.get_mut(*from) {
            *x = k;
        }
    }
    for lane in &mut tr.automation {
        if let AutoParam::Plugin { slot, .. } = &mut lane.param
            && let Some(&k) = to.get(usize::from(*slot))
            && let Ok(k) = u8::try_from(k)
        {
            *slot = k;
        }
    }
    if let Some(from) = mastering {
        for (k, ins) in tr.mixer.inserts.iter_mut().enumerate() {
            if let Some(ins) = ins {
                soundcraft_mix::mastering::mark(ins, k >= from);
            }
        }
    }
    Ok(json!({"track": t.0, "order": order}))
}

#[cfg(test)]
mod tests {
    use crate::Engine;
    use serde_json::json;
    use soundcraft_model::AutoParam;

    fn lane_slots(e: &Engine) -> Vec<(u8, String)> {
        let mut v: Vec<(u8, String)> = e.session().tracks[0]
            .automation
            .iter()
            .filter_map(|l| match &l.param {
                AutoParam::Plugin { slot, param } => Some((*slot, param.clone())),
                _ => None,
            })
            .collect();
        v.sort();
        v
    }

    #[test]
    fn inserts_and_their_lanes_move_together_and_one_undo_puts_them_back() {
        let mut e = Engine::default();
        e.execute("track.new", &json!({})).unwrap();
        let t = e.session().tracks[0].id.0;
        e.execute("mix.insert", &json!({"track": t, "plugin": "gain", "slot": 0})).unwrap();
        e.execute("mix.insert", &json!({"track": t, "plugin": "eq_1band", "slot": 2})).unwrap();
        e.execute("automation.set_point", &json!({"track": t, "param": "plugin:0:gain", "at": 0, "value": 0.5})).unwrap();
        e.session_mut().tracks[0].automation.push(soundcraft_model::AutomationLane::new(super::super::track_more::trim_param()));
        let before = lane_slots(&e);
        e.execute("mix.insert_order", &json!({"track": t, "order": [2, 1, 0]})).unwrap();
        let ins = &e.session().tracks[0].mixer.inserts;
        assert_eq!(ins[0].as_ref().map(|i| i.plugin.as_str()), Some("eq_1band"));
        assert!(ins[1].is_none());
        assert_eq!(ins[2].as_ref().map(|i| i.plugin.as_str()), Some("gain"));
        let after = lane_slots(&e);
        assert!(after.contains(&(2, "gain".into())), "{after:?}");
        assert!(after.contains(&(u8::MAX, "trim".into())), "the reserved lanes stay");
        e.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(lane_slots(&e), before);
        assert_eq!(e.session().tracks[0].mixer.inserts[0].as_ref().map(|i| i.plugin.as_str()), Some("gain"));
    }

    #[test]
    fn the_mastering_section_is_set_with_the_order_and_undone_with_it() {
        let mut e = Engine::default();
        e.execute("track.new", &json!({"kind": "master"})).unwrap();
        let t = e.session().tracks[0].id.0;
        for p in ["gain", "eq_1band", "trim"] {
            e.execute("mix.insert", &json!({"track": t, "plugin": p})).unwrap();
        }
        let at = |e: &Engine| soundcraft_mix::mastering::starts_at(&e.session().tracks[0].mixer.inserts);
        assert!(at(&e) >= 3);
        e.execute("mix.insert_order", &json!({"track": t, "order": [2, 0, 1], "mastering": 1})).unwrap();
        assert_eq!(at(&e), 1);
        e.execute("mix.insert_order", &json!({"track": t, "order": [0, 1, 2], "mastering": 2})).unwrap();
        assert_eq!(at(&e), 2, "the mark is taken off what is before it");
        e.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(at(&e), 1);
        assert!(e.execute("mix.insert_order", &json!({"track": t, "order": [0], "mastering": "x"})).is_err());
    }

    #[test]
    fn an_order_that_is_not_a_permutation_is_refused() {
        let mut e = Engine::default();
        e.execute("track.new", &json!({})).unwrap();
        let t = e.session().tracks[0].id.0;
        for order in [json!([0, 0]), json!([1, 2]), json!("x"), json!([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10])] {
            assert!(e.execute("mix.insert_order", &json!({"track": t, "order": order})).is_err(), "{order}");
        }
    }
}
