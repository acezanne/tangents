use super::*;

/// A device of my own in the dataset's format: a plain CC, a CC pair, an NRPN (14-bit), a CC and
/// an NRPN on one row, two modes on one controller, a placeholder, half an NRPN address, no
/// address at all, and a quoted field with commas.
pub(crate) const SYNTH: &str = "manufacturer,device,section,parameter_name,parameter_description,cc_msb,cc_lsb,cc_min_value,cc_max_value,cc_default_value,nrpn_msb,nrpn_lsb,nrpn_min_value,nrpn_max_value,nrpn_default_value,orientation,notes,usage
Acme,Box One,Filter,Cutoff,,74,,0,127,64,,,,,,0-based,,0~127: closed to open
Acme,Box One,Filter,Fine cutoff,,19,51,,,,,,,,,0-based,,
Acme,Box One,Osc,Detune,,,,,,,1,7,0,16383,8192,centered,,
Acme,Box One,Osc,Wave,,70,,0,127,,2,3,0,3,,0-based,,\"0: saw, 1: square, 2: triangle, 3: sine\"
Acme,Box One,Mod,Rate (sync),,80,,0,127,,,,,,,0-based,in sync mode,0-63: 1/4; 64-127: 1/8
Acme,Box One,Mod,Rate (free),,80,,0,127,,,,,,,0-based,in free mode,0~127: slow to fast
Acme,Box One,Misc,Parameter 12,,12,,,,,,,,,,0-based,,
Acme,Box One,Misc,Broken,,,,,,,5,,,,,0-based,,
Acme,Box One,Misc,Nothing,,,,,,,,,,,,0-based,,
Acme,Box One,Amp,\"Level, main\",,7,,0,200,300,,,,,,0-based,,
";

pub(crate) const KIT: &str = "manufacturer,device,section,sound_name,sound_description,midi_channel,note_number_min_value,note_number_max_value,note_number_default_value,comments,velocity_usage
Acme,Box One,Drums,Kick,,10,36,36,36,,
Acme,Box One,Drums,Snare,,10,38,38,,,
Acme,Box One,Drums,No note,,10,,,,,
";

#[test]
fn rows_become_parameters_and_the_incomplete_are_counted() {
    let d = parse(SYNTH, Some(KIT));
    assert_eq!((d.manufacturer.as_str(), d.name.as_str()), ("Acme", "Box One"));
    let names: Vec<&str> = d.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Cutoff", "Fine cutoff", "Detune", "Wave", "Rate (sync)", "Rate (free)", "Parameter 12", "Level, main"]);
    assert_eq!(d.skipped, 2, "half an NRPN, and no address");
    let p = |n: &str| d.params.iter().find(|p| p.name == n).unwrap();
    assert_eq!(p("Cutoff").cc, Some((DeviceAddr::Cc7(74), Span { min: 0, max: 127, default: Some(64) })));
    assert_eq!(p("Fine cutoff").cc.map(|c| (c.0, c.1.max)), Some((DeviceAddr::Cc14(19, 51), 16383)), "a pair: 14 bits");
    assert_eq!(p("Detune").nrpn.map(|c| c.0), Some(DeviceAddr::Nrpn14(1, 7)));
    assert_eq!(p("Detune").orientation, Orientation::Centered);
    // Both addresses: the finer one, unless the row is told otherwise.
    assert_eq!(p("Detune").chosen(None).map(|c| c.0), Some(DeviceAddr::Nrpn14(1, 7)));
    assert_eq!(p("Wave").chosen(None).map(|c| c.0), Some(DeviceAddr::Cc7(70)), "0-127 is finer than 0-3");
    assert_eq!(p("Wave").chosen(Some(Via::Nrpn)).map(|c| c.0), Some(DeviceAddr::Nrpn7(2, 3)));
    assert!(p("Wave").discrete() && p("Rate (sync)").discrete() && !p("Rate (free)").discrete());
    // Two modes on one controller: both, apart.
    assert_ne!(p("Rate (sync)").key(), p("Rate (free)").key());
    assert!(p("Parameter 12").placeholder() && !p("Cutoff").placeholder());
    // Out-of-range numbers kept within what the address carries.
    assert_eq!(p("Level, main").cc.map(|c| c.1), Some(Span { min: 0, max: 127, default: Some(127) }));
    // Sections in file order.
    assert_eq!(d.sections().iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["Filter", "Osc", "Mod", "Misc", "Amp"]);
    // The kit: notes by default, else the lowest; none, left out.
    assert_eq!(
        d.triggers.iter().map(|t| (t.name.as_str(), t.note, t.channel)).collect::<Vec<_>>(),
        [("Kick", 36, Some(10)), ("Snare", 38, Some(10))]
    );
}

#[test]
fn malformed_files_read_as_far_as_they_go() {
    assert!(parse("", None).params.is_empty());
    let d = parse("just,some,words\n1,2,3\n", None);
    assert_eq!((d.params.len(), d.skipped), (0, 1));
    // Columns in another order, with spaces and capitals; a missing usage column.
    let d = parse("Parameter Name,CC MSB,Device,Manufacturer\nVolume,7,X,Y\nToo big,300,X,Y\n", None);
    assert_eq!((d.params.len(), d.skipped, d.manufacturer.as_str()), (1, 1, "Y"));
    assert!(parse_triggers("nonsense").is_empty());
}

#[test]
fn the_index_lists_the_dataset_and_the_users_apart_and_never_writes_the_dataset() {
    let dir = crate::tempdir::TempDir::new("devices");
    let data = dir.join("midi-guide");
    let user = dir.join("user");
    std::fs::create_dir_all(data.join("Acme")).unwrap();
    std::fs::create_dir_all(data.join("Other Maker")).unwrap();
    std::fs::write(data.join("LICENSE"), "licence").unwrap();
    std::fs::write(data.join("Acme/Box One.csv"), SYNTH).unwrap();
    std::fs::write(data.join("Acme/Box One.triggers.csv"), KIT).unwrap();
    std::fs::write(data.join("Other Maker/Box One.csv"), SYNTH).unwrap();
    std::fs::write(data.join("Acme/readme.txt"), "not a device").unwrap();
    let before = snapshot(&data);
    // No user folder yet: the dataset only.
    let ix = Index::scan(Some(&data), Some(&user));
    assert_eq!(ix.entries.len(), 2, "the same device under two makers, as it is");
    assert!(ix.entries.iter().all(|e| !e.id.user));
    let acme = ix.find(&DeviceRef { manufacturer: "Acme".into(), device: "Box One".into(), user: false }).unwrap();
    assert!(acme.triggers.is_some());
    assert_eq!(load(acme).triggers.len(), 2);
    assert_eq!(ix.filtered("acme box").len(), 1);
    assert_eq!(ix.filtered("box").len(), 2);
    // The user's: a template written to their folder, a loose file named by its maker.
    let p = new_from_template(&user).unwrap();
    assert!(p.starts_with(&user));
    let p2 = new_from_template(&user).unwrap();
    assert_ne!(p, p2, "replaces nothing");
    let ix = Index::scan(Some(&data), Some(&user));
    let mine: Vec<_> = ix.entries.iter().filter(|e| e.id.user).collect();
    assert_eq!(mine.len(), 2);
    assert_eq!(mine[0].id.manufacturer, "My Maker");
    assert!(!load(mine[0]).params.is_empty());
    // A device gone: not found, nothing fails.
    assert!(ix.find(&DeviceRef { manufacturer: "Gone".into(), device: "X".into(), user: false }).is_none());
    assert!(
        load(&Entry { id: DeviceRef { manufacturer: "Gone".into(), device: "X".into(), user: false }, path: dir.join("none.csv"), triggers: None })
            .params
            .is_empty()
    );
    // No dataset: the user's only.
    let ix = Index::scan(None, Some(&user));
    assert!(ix.entries.iter().all(|e| e.id.user) && ix.dataset.is_none());
    assert_eq!(snapshot(&data), before, "the dataset's folder is never written");
}

fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push((p.clone(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn the_shipped_dataset_reads_whole_with_its_licence_and_credit() {
    let Some(dir) = dataset_dir(None) else { panic!("the dataset ships with the app (assets/devices/midi-guide)") };
    assert!(dir.join("LICENSE").is_file());
    let ix = Index::scan(Some(&dir), None);
    assert!(ix.entries.len() > 400, "{}", ix.entries.len());
    // Every file reads; most rows give a parameter.
    let (mut params, mut skipped) = (0, 0);
    for e in &ix.entries {
        let d = load(e);
        params += d.params.len();
        skipped += d.skipped;
    }
    assert!(params > 10 * skipped.max(1), "{params} parameters, {skipped} skipped");
    assert!(ix.entries.iter().any(|e| e.triggers.is_some()));
    assert!(CREDIT.contains("midi guide") && CREDIT.contains("cc by-sa 4.0") && CREDIT_URL == "https://midi.guide");
}

#[test]
fn the_generic_device_names_the_midi_controllers() {
    let g = generic::device();
    let p = |n: &str| g.params.iter().find(|p| p.name == n).unwrap();
    assert_eq!(p("cutoff").cc.map(|c| c.0), Some(DeviceAddr::Cc7(74)));
    assert_eq!(p("pan").orientation, Orientation::Centered);
    assert!(p("sustain pedal").discrete());
    let keys: std::collections::HashSet<String> = g.params.iter().map(Param::key).collect();
    assert_eq!(keys.len(), g.params.len());
}
