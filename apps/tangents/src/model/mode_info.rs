//! A short word on each mode of the scale list (see `model::scales`), for the key panel: its
//! character and where it tends to turn up. Lowercase, one to three sentences each.

/// The word on `mode`; None for a name the list does not have.
pub fn info(mode: &str) -> Option<&'static str> {
    TEXTS.iter().find(|t| t.0 == mode).map(|t| t.1)
}

static TEXTS: [(&str, &str); 110] = [
    ("major", "bright and settled: every chord leans home to the root. the default for pop hooks, anthems and big uplifting drops."),
    ("minor", "the natural minor, or aeolian: darker and more inward than major. the backbone of most techno, trance and drum & bass."),
    ("dorian", "minor with a raised sixth, so it sounds hopeful rather than sad. a staple of deep house, funk and jazzy grooves."),
    ("phrygian", "minor with a lowered second that half-steps onto the root. tense and dramatic; dark techno, metal and flamenco-tinged lines."),
    ("lydian", "major with a raised fourth: floating, dreamy, a little unreal. film scores and airy synth pads love it."),
    ("mixolydian", "major with a lowered seventh: bright but loose, never quite resolved. rock riffs, blues-funk and festival house."),
    ("locrian", "the darkest of the church modes, its fifth flattened so the root never feels stable. use it for unease and grinding basslines."),
    (
        "harmonic minor",
        "natural minor with a raised seventh, giving a strong pull home and an exotic leap between the sixth and seventh. classical drama, trance leads and neoclassical runs.",
    ),
    (
        "melodic minor",
        "minor with both the sixth and seventh raised: smooth and modern. jazz harmony is built on it, and it suits elegant minor melodies.",
    ),
    ("major pentatonic", "five notes, no half steps, so nothing ever clashes. folk, country, pop melodies and easy improvising."),
    (
        "minor pentatonic",
        "five notes from natural minor without the tense ones. the first scale most players learn for blues, rock and hip-hop hooks.",
    ),
    ("major blues", "major pentatonic plus a flattened third as a passing note. sweet with a bluesy bend: country, soul and gospel licks."),
    ("minor blues", "minor pentatonic plus the flattened fifth, the classic blue note. gritty and expressive: blues, rock and funky basslines."),
    (
        "whole tone",
        "six notes a whole step apart, with no centre of gravity. dreamy, suspended, slightly uncanny; think dream sequences and impressionist colour.",
    ),
    ("chromatic", "all twelve notes: no key at all. for runs, glitchy textures, and when snapping should not limit you."),
    (
        "bebop",
        "mixolydian with an added major seventh as a passing note, eight notes in all. keeps swinging eighth-note lines landing on chord tones.",
    ),
    (
        "diminished",
        "the whole-half diminished scale: whole and half steps in turn, symmetric every minor third. tense and slippery, for diminished chords and suspense.",
    ),
    (
        "ionian pentatonic",
        "a five-note major colour that keeps the fourth and drops the second and sixth. open and sturdy, good for simple bright riffs.",
    ),
    ("mixolydian pentatonic", "five notes from mixolydian with its flat seventh kept. a rootsy, rocking major sound."),
    ("ritusen", "a japanese-flavoured pentatonic, major-ish but without a third. gentle and pastoral."),
    ("egyptian", "a suspended pentatonic with no third, neither major nor minor. open and ancient-sounding; good for drones and modal grooves."),
    ("neapolitan major pentatonic", "a pentatonic with a lowered second hard against the root. strange and tense for a five-note scale."),
    ("vietnamese 1", "a minor-sounding pentatonic with wide gaps. sparse and melancholy."),
    (
        "pelog",
        "a western reading of a javanese gamelan tuning: half steps and wide leaps side by side. hypnotic and metallic, lovely for bell and mallet sounds.",
    ),
    ("kumoijoshi", "a japanese pentatonic with a lowered second. haunting and spare, made for koto-like plucks."),
    ("hirajoshi", "a japanese pentatonic of half steps and major thirds. instantly evocative; a favourite for plucked leads and ambient textures."),
    ("iwato", "a dark japanese pentatonic with a lowered second and fifth. stark and ominous."),
    ("in-sen", "a japanese pentatonic with a lowered second and seventh. melancholy but poised; shakuhachi-like lines."),
    ("lydian pentatonic", "five notes with lydian's raised fourth. bright, open and a little magical."),
    ("malkos raga", "a pentatonic from indian classical music with no second or fifth. meditative and minor, built for slow drones."),
    ("locrian pentatonic", "five notes from locrian, flattened fifth included. unstable and dark."),
    ("minor six pentatonic", "minor pentatonic with a major sixth in place of the flat seventh. a dorian, slightly jazzy minor."),
    ("flat three pentatonic", "a major pentatonic with its third lowered. somewhere between major and minor, with a bluesy lean."),
    ("flat six pentatonic", "a major pentatonic with its sixth lowered. bittersweet; good for wistful melodies."),
    ("scriabin", "a five-note set with a lowered second and no fourth or seventh. mystical and unresolved."),
    ("whole tone pentatonic", "five notes from the whole tone scale. floating and keyless, a little easier to tame than the full six."),
    ("lydian #5p pentatonic", "a pentatonic with lydian's raised fourth and an augmented fifth. shimmering and otherworldly."),
    ("lydian dominant pentatonic", "five notes from lydian dominant: raised fourth, flat seventh. bright with a funky edge."),
    ("minor #7m pentatonic", "minor pentatonic with a major seventh instead of the flat one. a dark minor that still pulls hard to the root."),
    ("super locrian pentatonic", "five tense notes from the altered scale. jazz tension in a small package."),
    ("minor hexatonic", "minor without its sixth: six notes, no awkward clashes. a natural fit for minor riffs and melodies."),
    ("augmented", "a symmetric six-note scale of half steps and minor thirds. it repeats every major third, so it sounds circular and futuristic."),
    ("piongio", "a six-note scale with a dorian-like minor sixth. modal and folky."),
    ("prometheus neapolitan", "the prometheus scale with a lowered second. mysterious and tense."),
    ("prometheus", "a six-note scale named after scriabin's prometheus: whole steps, a raised fourth, no fifth. hazy and visionary."),
    ("mystery #1", "a six-note set with a lowered second and raised fourth. puzzling and unsettled, as the name promises."),
    ("six tone symmetric", "alternating half steps and minor thirds in a repeating six-note pattern. tight, chromatic and strangely balanced."),
    ("messiaen's mode #5", "a sparse symmetric mode that repeats every half octave. stark and luminous."),
    ("locrian major", "locrian's dark lower half joined to a major-ish second and third. dramatic and arabic-tinged."),
    ("double harmonic lydian", "a lydian mode with two augmented seconds. lush and exotic."),
    ("altered", "the super locrian: every tension a dominant chord can hold. jazz players use it over altered dominants on the way home."),
    ("locrian #2", "locrian with a natural second, a touch less bleak. the sound of jazz half-diminished chords."),
    ("mixolydian b6", "major on the bottom, minor on top: hopeful turning wistful. also called aeolian dominant; great for cinematic progressions."),
    (
        "lydian dominant",
        "major with a raised fourth and flat seventh. bright and bluesy at once: fusion, video-game themes and jazz over dominant chords.",
    ),
    ("lydian augmented", "lydian with a raised fifth as well. weightless and glassy, hard to settle."),
    ("dorian b2", "dorian with a lowered second, also called phrygian ♮6. dark and jazzy."),
    ("ultralocrian", "locrian with a diminished fourth and seventh: about as unstable as a seven-note scale gets."),
    ("locrian 6", "locrian with a natural sixth, a mode of harmonic minor. sinister with a flicker of light."),
    ("augmented heptatonic", "a seven-note scale with an augmented second and raised fifth. bright, tense and unusual."),
    ("dorian #4", "dorian with a raised fourth: the romanian or ukrainian dorian. haunted and folk-flavoured."),
    ("lydian diminished", "a lydian colour over a minor third and flattened fifth. bright and dark at the same time."),
    ("leading whole tone", "a whole tone scale with a leading note back to the root. keeps the float but lets the music land."),
    ("lydian minor", "lydian on the bottom, minor on top. luminous turning dusky."),
    ("phrygian dominant", "phrygian with a major third: the sound of flamenco, klezmer and middle eastern pop. dramatic and full of heat."),
    ("neapolitan minor", "harmonic minor with a lowered second. dark, operatic and grand."),
    ("neapolitan major", "melodic minor with a lowered second. smooth but uneasy, used for unexpected colour."),
    ("harmonic major", "major with a lowered sixth: bright with a shadow. a favourite for sudden emotional turns."),
    ("double harmonic major", "two augmented seconds give it a strongly exotic, byzantine sound. also known as the arabic or gypsy major scale."),
    ("hungarian minor", "harmonic minor with a raised fourth. fiery and dramatic; a classic of eastern european and gypsy-jazz flavour."),
    ("hungarian major", "a bright scale with an augmented second near the root. playful and exotic."),
    ("oriental", "a scale of half steps and augmented seconds with a flattened fifth. intensely exotic and tense."),
    ("flamenco", "a phrygian-based scale with both thirds, for andalusian guitar runs. passionate and dramatic."),
    ("todi raga", "a western reading of raga todi: lowered second, third and sixth with a raised fourth. deep, serious and devotional."),
    ("persian", "a scale with a lowered second and fifth and a major third. dense, ornate and mysterious."),
    ("enigmatic", "verdi's enigmatic scale, mostly whole steps climbing to a leading note. strange and searching."),
    ("major augmented", "major with an augmented fifth. sunny but restless."),
    ("lydian #9", "lydian with a raised second as well. bright and jazzy with an exotic twist."),
    ("dorian b5", "dorian with a flattened fifth. murky and modern."),
    ("phrygian b4", "phrygian with a lowered fourth. claustrophobic and dark."),
    ("mixolydian b2", "mixolydian with a lowered second. funky and tense."),
    ("lydian augmented #2", "lydian augmented with a raised second. dazzling and unstable."),
    ("locrian bb7", "locrian with a doubly lowered seventh. bleak and disorienting."),
    ("lydian augmented dominant", "a lydian dominant with a raised fifth. bright, tense and jazzy."),
    ("locrian #2 b4", "a half-diminished mode with a lowered fourth. dark jazz colour."),
    ("altered bb3", "the altered scale with a lowered third. extreme dominant tension."),
    ("lydian #6", "lydian with a raised sixth. shimmering and peculiar."),
    ("mixolydian augmented", "mixolydian with a raised fifth. loose and bright with a twist."),
    ("aeolian #4", "natural minor with a raised fourth. moody and a little magical."),
    ("locrian dominant", "a locrian-like scale with a major third. tense and dark, with a dominant snap."),
    ("ionian #2", "major with a raised second. bright with a bluesy kink."),
    ("ultralocrian bb3", "ultralocrian with a lowered third too. extreme and unsettling."),
    ("lydian #2 #6", "lydian with raised second and sixth. bright, crowded and strange."),
    ("ultraphrygian", "phrygian with a lowered fourth and diminished seventh. dark and claustrophobic."),
    ("ionian augmented #2", "major with an augmented fifth and a raised second. bright and wobbly."),
    ("locrian bb3 bb7", "locrian squeezed even darker with lowered third and seventh. for the bleakest moments."),
    ("messiaen's mode #4", "a symmetric eight-note mode repeating every half octave. dense and colourful."),
    ("purvi raga", "a western reading of raga purvi, with lowered second and sixth and a raised fourth. evening raga colour: serious and longing."),
    ("spanish heptatonic", "phrygian with both a minor and a major third. the spanish sound in one scale."),
    ("bebop minor", "dorian with an added major third as a passing note. keeps eighth-note jazz lines on the beat."),
    ("bebop major", "major with an added raised fifth as a passing note. smooth jazz runs that land on chord tones."),
    ("bebop locrian", "locrian with an added natural fifth. a jazz scale for half-diminished chords."),
    ("minor bebop", "melodic minor with an added flat sixth. flowing jazz minor lines."),
    ("ichikosucho", "a japanese scale: major with both a perfect and a raised fourth. bright and serene."),
    ("minor six diminished", "minor with an added passing note between its fifth and sixth. a jazz scale that smooths minor sixth chords."),
    (
        "half-whole diminished",
        "alternating half and whole steps, symmetric every minor third. the classic jazz colour for dominant chords with tension.",
    ),
    ("kafi raga", "a western reading of raga kafi: a dorian-like minor with both sevenths. folk-like and warm."),
    ("messiaen's mode #6", "a symmetric mode of whole and half steps repeating every half octave. glowing and ambiguous."),
    ("composite blues", "major and minor blues combined. every blue note in one scale, for expressive bends and slides."),
    ("messiaen's mode #3", "a nine-note symmetric mode repeating every major third. rich and kaleidoscopic."),
    ("messiaen's mode #7", "a ten-note symmetric mode, nearly chromatic. dense, luminous and wide open."),
];

#[cfg(test)]
mod tests {
    use super::info;
    use crate::model::scales::mode_names;

    #[test]
    fn every_mode_has_a_short_lowercase_word() {
        for m in mode_names() {
            let t = info(m).unwrap_or_else(|| panic!("no word on {m}"));
            assert_eq!(t, t.to_lowercase(), "{m}");
            let sentences = t.matches(". ").count() + 1;
            assert!((1..=3).contains(&sentences) && t.len() < 200, "{m}: {sentences} sentences, {} chars", t.len());
        }
    }
}
