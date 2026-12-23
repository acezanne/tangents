//! A haiku on each mode of the scale list (see `model::scales`), for the key panel and the chord
//! sheet's key and scale: its character, and mostly the note that tells it from the others.
//! Three lines of five, seven and five syllables, lowercase.

/// A mode's haiku.
pub type Haiku = [&'static str; 3];

/// The haiku on `mode`; None for a name the list does not have.
pub fn haiku(mode: &str) -> Option<&'static Haiku> {
    HAIKUS.iter().find(|t| t.0 == mode).map(|t| &t.1)
}

static HAIKUS: [(&str, Haiku); 110] = [
    ("major", ["shoes off, kettle on", "every chord knows the way home", "sun on the doorstep"]),
    ("minor", ["rain on the window", "the third leans low and listens", "night bus, hood up, bass"]),
    ("dorian", ["minor, but it winks", "the raised sixth props a door wide", "funk strolls right on in"]),
    ("phrygian", ["one half step from home", "something breathes behind the root", "do not turn around"]),
    ("lydian", ["the fourth floats up high", "gravity takes the day off", "feet forget the floor"]),
    ("mixolydian", ["major in old jeans", "the flat seventh shrugs and grins", "no rush to get home"]),
    ("locrian", ["the fifth has gone soft", "even the root feels wobbly", "mind the missing stair"]),
    ("harmonic minor", ["velvet cape, raised brow", "the seventh leaps the wide gap", "and lands on the root"]),
    ("melodic minor", ["minor climbs the stairs", "sixth and seventh raised, smooth shoes", "jazz waits at the top"]),
    ("major pentatonic", ["five friends, no quarrels", "not one half step in the house", "play any, all smile"]),
    ("minor pentatonic", ["five notes, one old road", "wrong turns simply are not there", "riffs walk it barefoot"]),
    ("major blues", ["sweet tea, crooked straw", "the low third slides up to high", "porch swing keeps the time"]),
    ("minor blues", ["fourth, blue note, then fifth", "the bent one in the middle", "makes the whole pie sweet"]),
    ("whole tone", ["all steps the same size", "no door marked home anywhere", "the dream just drifts on"]),
    ("chromatic", ["twelve notes, no guest list", "every wrong one has a seat", "mind the elbows, friends"]),
    ("bebop", ["one extra seventh", "eight notes so the swing lands right", "down the stairs, no trip"]),
    ("diminished", ["whole step, half step, whole", "the spiral stair has no top", "hold the rail, hold it"]),
    ("ionian pentatonic", ["half step up, then leap", "the third leans into the fourth", "bright gaps in the fence"]),
    ("mixolydian pentatonic", ["flat seventh, big boots", "second and sixth stayed at home", "five notes stomp the floor"]),
    ("ritusen", ["no third, no weather", "neither glad nor sorry, just", "grass beside a lake"]),
    ("egyptian", ["the third is missing", "ask the sphinx, it will not say", "major or minor"]),
    ("neapolitan major pentatonic", ["third, fourth, flat fifth squeeze", "three on a very small couch", "the root sits apart"]),
    ("vietnamese 1", ["minor and sparing", "fifth and low sixth stand close by", "mist fills in the rest"]),
    ("pelog", ["small bronze bells wake up", "close steps, a leap, then close steps", "the air hums along"]),
    ("kumoijoshi", ["one plucked string, then snow", "the low second leans on home", "no third leaves a track"]),
    ("hirajoshi", ["petals, then big gaps", "two half steps lean in to talk", "the strings do the rest"]),
    ("iwato", ["dark rock in dark surf", "low second, fifth worn away", "the moon keeps its coat"]),
    ("in-sen", ["bamboo breath, held long", "the low second bows to home", "sorrow sits up straight"]),
    ("lydian pentatonic", ["five kites, one high fourth", "tugging gently at its thread", "the sky tugs right back"]),
    ("malkos raga", ["second, fifth: both out", "a low drone pours midnight tea", "nobody hurries"]),
    ("locrian pentatonic", ["five steps, one is loose", "the flat fifth creaks underfoot", "the cellar says hi"]),
    ("minor six pentatonic", ["minor, sleeves rolled up", "the bright sixth brings lemonade", "shade with a warm edge"]),
    ("flat three pentatonic", ["the third took a dive", "the other four kept smiling", "half a grin, half blue"]),
    ("flat six pentatonic", ["postcard from the beach", "the low sixth smudges the ink", "wish you were still here"]),
    ("scriabin", ["low second, high sixth", "the fourth is not at its desk", "candles lean to look"]),
    ("whole tone pentatonic", ["whole tones, one skipped out", "a small hole in the daydream", "peek through, float along"]),
    ("lydian #5p pentatonic", ["fourth and fifth both raised", "glass stairs up a soap bubble", "tread very lightly"]),
    ("lydian dominant pentatonic", ["high fourth, low seventh", "a peacock in running shoes", "struts, then sprints, then struts"]),
    ("minor #7m pentatonic", ["black coat, one gold pin", "the high seventh points at home", "and home points right back"]),
    ("super locrian pentatonic", ["both thirds, a flat fifth", "five small cats inside one sack", "jazz loosens the string"]),
    ("minor hexatonic", ["the sixth stayed in bed", "the raised seventh got up first", "and put the lights on"]),
    ("augmented", ["three doors, all alike", "every major third, the same", "which way did we come"]),
    ("piongio", ["no third in this tune", "the sixth and seventh hum it", "fields nod, keep walking"]),
    ("prometheus neapolitan", ["borrowed spark, low step", "the fourth stands up on tiptoe", "something starts to glow"]),
    ("prometheus", ["no fifth to lean on", "whole steps climbing through the smoke", "warm light up ahead"]),
    ("mystery #1", ["who tiptoed just now", "one half step, then big strides off", "footprints, no suspect"]),
    ("six tone symmetric", ["half step, skip, half step", "six dancers hold one circle", "each thinks they lead it"]),
    ("messiaen's mode #5", ["clusters, then clear sky", "half an octave, and again", "two moons, one still pond"]),
    ("locrian major", ["bright up to the fourth", "then the floor tiles turn to dusk", "walk on, candle out"]),
    ("double harmonic lydian", ["two wide jumps, silk sleeves", "the fourth lifts a gold lantern", "the low second hides"]),
    ("altered", ["every note is bent", "all the spice jars open now", "then, at last, plain rice"]),
    ("locrian #2", ["the fifth still sags, but", "the second has found its feet", "half a smile at dusk"]),
    ("mixolydian b6", ["it starts out in sun", "the low sixth draws the curtains", "credits roll, one tear"]),
    ("lydian dominant", ["high fourth, lazy stride", "the flat seventh tips its hat", "a cloud with a groove"]),
    ("lydian augmented", ["fourth and fifth let go", "two balloons slip from one hand", "nobody looks down"]),
    ("dorian b2", ["low ceiling, bright sixth", "duck your head as you come in", "the band is still on"]),
    ("ultralocrian", ["each note leans too far", "a tall stack of wet teacups", "shh, nobody sneeze"]),
    ("locrian 6", ["cellar, one lit match", "the raised sixth shows you the door", "it may not open"]),
    ("augmented heptatonic", ["a skip, then a crowd", "thirds, fourth, fifth elbow for room", "the top seat sits free"]),
    ("dorian #4", ["minor, high boots on", "the raised fourth kicks up the dust", "old songs, new splinters"]),
    ("lydian diminished", ["minor third below", "a bright fourth waves from the roof", "rain with the sun out"]),
    ("leading whole tone", ["the dream drifts, but look", "one half step under the root", "a door back to bed"]),
    ("lydian minor", ["noon down on the lawn", "the low sixth turns on the lamps", "shadows stretch and yawn"]),
    ("phrygian dominant", ["hot stone, shuttered noon", "low second and major third", "strike a match between"]),
    ("neapolitan minor", ["the curtain is red", "low second, then high seventh", "somebody will faint"]),
    ("neapolitan major", ["silk gloves, one odd thumb", "smooth on top, but the second", "sits a little low"]),
    ("harmonic major", ["picnic, one dark cloud", "the low sixth drifts past the sun", "chills, then cake again"]),
    ("double harmonic major", ["leap low and leap high", "two wide gaps and gold between", "the market wakes up"]),
    ("hungarian minor", ["the fiddle sees red", "the fourth jumps up on the chair", "plates begin to dance"]),
    ("hungarian major", ["a hop off the root", "both thirds giggle in the yard", "the high fourth cartwheels"]),
    ("oriental", ["the flat fifth smoulders", "two gaps wide enough to hide", "a whole caravan"]),
    ("flamenco", ["both thirds, both proud, clap", "the low second stamps a heel", "dust hangs in the light"]),
    ("todi raga", ["slow morning, bowed head", "the raised fourth burns like incense", "time folds up its mat"]),
    ("persian", ["carpet of close knots", "flat fifth tucked beside the fourth", "a thread leads you home"]),
    ("enigmatic", ["low step, then long strides", "whole tones up a hidden stair", "who left the light on"]),
    ("major augmented", ["sunshine, stretched too tight", "the raised fifth cannot sit still", "ants in the deck chair"]),
    ("lydian #9", ["high second, high fourth", "two cats up on the same shelf", "purring in bright keys"]),
    ("dorian b5", ["pond fog, neon sign", "the flat fifth blinks on and off", "the bright sixth still hums"]),
    ("phrygian b4", ["root, second, third, fourth", "four in a lift built for two", "please breathe in by turns"]),
    ("mixolydian b2", ["grin with a chipped tooth", "the low second trips the groove", "the groove likes it, though"]),
    ("lydian augmented #2", ["second, fourth, fifth: up", "a chandelier on a swing", "bright, so hold your hats"]),
    ("locrian bb7", ["the compass spins round", "even the seventh sinks low", "which way was the door"]),
    ("lydian augmented dominant", ["whole steps, springy shoes", "the fifth bounced and stuck up there", "seventh kept its cool"]),
    ("locrian #2 b4", ["the fourth slid down, close", "it sits right above the third", "smoky bar, two stools"]),
    ("altered bb3", ["root, then two half steps", "then whole tones drift out the door", "tension leaves no note"]),
    ("lydian #6", ["the sixth climbed up high", "the seventh is next door now", "thin wall, so they sing"]),
    ("mixolydian augmented", ["loose shirt, one shoe tight", "the raised fifth will not relax", "the seventh naps on"]),
    ("aeolian #4", ["grey sea, one green flash", "the raised fourth is up to tricks", "the tide acts surprised"]),
    ("locrian dominant", ["trapdoor, major third", "it grins while the fifth gives way", "snap, and you are through"]),
    ("ionian #2", ["the second steps up", "right beside the major third", "bump, grin, carry on"]),
    ("ultralocrian bb3", ["the third sinks down too", "low notes huddled on the rug", "nobody looks up"]),
    ("lydian #2 #6", ["three pairs, leaning close", "half steps whisper, then a leap", "one loud, bright party"]),
    ("ultraphrygian", ["low hall, lower beams", "steps come in close twos and threes", "somebody hums back"]),
    ("ionian augmented #2", ["second and fifth up", "a table with two long legs", "the soup finds its way"]),
    ("locrian bb3 bb7", ["third and seventh sink", "the lamp goes, and then the stairs", "sit, the dark is soft"]),
    ("messiaen's mode #4", ["four notes packed, a gap", "half an octave on, the same", "stained glass in thick lead"]),
    ("purvi raga", ["the sun goes, slowly", "low second, fourth plain and raised", "birds count themselves home"]),
    ("spanish heptatonic", ["two thirds, one guitar", "minor sighs and major struts", "the plaza takes sides"]),
    ("bebop minor", ["a spare third slipped in", "so the eighths land on their feet", "cool cats, minor key"]),
    ("bebop major", ["between fifth and sixth", "one quick note to keep the beat", "butter on warm toast"]),
    ("bebop locrian", ["fifths in both sizes", "the flat one frowns, the true nods", "the line strolls between"]),
    ("minor bebop", ["both sevenths on board", "one sighs down, one pulls for home", "the line swings them both"]),
    ("ichikosucho", ["two fourths share the shrine", "one stands plain and one stands tall", "koi blink in the sun"]),
    ("minor six diminished", ["fifth, step, step to sixth", "a small bridge for minor chords", "the river approves"]),
    ("half-whole diminished", ["half step, whole step, half", "the chord wants so much to land", "let it want a while"]),
    ("kafi raga", ["both thirds, both sevenths", "late spring, colour in the air", "neighbours sing along"]),
    ("messiaen's mode #6", ["whole, whole, half, half, turn", "half an octave on, once more", "lamps down a long street"]),
    ("composite blues", ["all the blues at once", "sweet and gritty share one plate", "slide, bend, lick the spoon"]),
    ("messiaen's mode #3", ["three equal mirrors", "nine notes tumble into place", "turn the tube again"]),
    ("messiaen's mode #7", ["ten of the twelve came", "two chairs left for quiet guests", "the room glows, all hum"]),
];

#[cfg(test)]
mod tests {
    use super::{HAIKUS, haiku};
    use crate::model::scales::mode_names;

    #[test]
    fn every_mode_has_a_haiku_of_its_own_in_three_short_lines() {
        for m in mode_names() {
            let h = haiku(m).unwrap_or_else(|| panic!("no haiku on {m}"));
            for l in h {
                assert_eq!(*l, l.to_lowercase(), "{m}");
                assert!(!l.trim().is_empty() && l.trim() == *l && l.chars().count() <= 38, "{m}: {l}");
            }
        }
        assert_eq!(HAIKUS.len(), mode_names().len(), "none for a mode that is not there");
        let mut lines: Vec<&str> = HAIKUS.iter().flat_map(|h| h.1).collect();
        let n = lines.len();
        lines.sort_unstable();
        lines.dedup();
        assert_eq!(lines.len(), n, "no line twice");
    }
}
