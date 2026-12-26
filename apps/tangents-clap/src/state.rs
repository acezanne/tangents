//! A plugin's settings as the host keeps them: text, a line for each parameter.
//!
//! ```text
//! tangents-clap 1
//! tg-plate
//! level 0
//! material 4
//! ```
//!
//! The first line names the format, the second the device, then every parameter of the device by
//! its own id with its value (the device's own, not the host's). Being by id, settings kept by an
//! older build load into a newer one whose device has more parameters (those keep their
//! defaults) or fewer (the lines left over are passed by), and the effect's load into the
//! instrument and back.
//!
//! What is read comes from a file anyone may have written: it is taken as hostile, kept short
//! ([`MOST`]), and a value is only a number to the reader (the device brings it into range).

/// The format's name and version, the first line.
const HEAD: &str = "tangents-clap 1";
/// The most bytes read: far more than any device's settings are.
pub const MOST: usize = 64 * 1024;

/// The settings `values` (parameter ids and values) of `device`.
pub fn write<'a>(device: &str, values: impl Iterator<Item = (&'a str, f32)>) -> Vec<u8> {
    let mut out = format!("{HEAD}\n{device}\n");
    for (id, value) in values {
        out.push_str(&format!("{id} {value}\n"));
    }
    out.into_bytes()
}

/// The parameter ids and values in `data`, if it is settings of `device`. Lines that are not a
/// parameter and a number are passed by.
pub fn read<'a>(device: &str, data: &'a [u8]) -> Option<Vec<(&'a str, f32)>> {
    if data.len() > MOST {
        return None;
    }
    let mut lines = std::str::from_utf8(data).ok()?.lines();
    if lines.next() != Some(HEAD) || lines.next() != Some(device) {
        return None;
    }
    Some(
        lines
            .filter_map(|line| {
                let (id, value) = line.split_once(' ')?;
                Some((id, value.parse::<f32>().ok()?))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_back_to_the_bit() {
        let values = [("level", -3.300_000_2_f32), ("size", 123.456_79), ("tiny", 1.0e-30), ("material", 4.0)];
        let data = write("tg-plate", values.iter().copied());
        let back = read("tg-plate", &data).unwrap();
        assert_eq!(back.len(), values.len());
        for ((id, value), (was_id, was)) in back.iter().zip(values) {
            assert_eq!((*id, value.to_bits()), (was_id, was.to_bits()));
        }
    }

    #[test]
    fn another_devices_settings_or_anything_else_is_refused() {
        let data = write("tg-plate", [("level", 1.0)].into_iter());
        assert!(read("tg-other", &data).is_none());
        for junk in [&b""[..], b"tangents-clap 2\ntg-plate\n", b"\xff\xfe\x00", b"tg-plate\nlevel 1\n"] {
            assert!(read("tg-plate", junk).is_none(), "{junk:?}");
        }
        assert!(read("tg-plate", &vec![b'a'; MOST + 1]).is_none());
    }

    #[test]
    fn lines_that_say_nothing_are_passed_by() {
        let data = b"tangents-clap 1\ntg-plate\nlevel 2\n\nnonsense\nsize big\nmix 30 \n damping 1\nwidth 0.5\n";
        assert_eq!(read("tg-plate", data).unwrap(), vec![("level", 2.0), ("width", 0.5)]);
    }
}
