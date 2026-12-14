//! Legacy GoAnimate TTS voice ids mapped to espeak-ng voices.
//!
//! The classic studio offered ~440 voices from several vendors (Vocalware,
//! ReadLoud, Acapela, Ivona, ...). Those that can still be heard are in
//! [`crate::online_voices`]; every other id collapses to a language + gender variant. The table below was
//! generated from Wrapper: Offline's `tts/info.json`; ids ending in `_legacy`
//! refer to the same voice under its older name.

/// (espeak language, gender, legacy voice ids)
const LEGACY_VOICES: &[(&str, &str, &[&str])] = &[
    ("ar", "F", &["laila"]),
    ("ar", "M", &["maged", "tarik"]),
    ("ca", "F", &["montserrat", "rita", "rita1"]),
    ("ca", "M", &["jordi"]),
    ("cy", "F", &["gwyneth"]),
    ("cy", "M", &["geraint"]),
    ("da", "F", &["frida", "naja"]),
    ("da", "M", &["mads", "magnus"]),
    ("de", "F", &["gudrun", "gudrun1", "hans", "katrin", "katrin1", "katrin2", "klara", "lena", "marlene"]),
    ("de", "M", &["alex", "alex1", "dieter", "dieterv3", "leopold", "leopold1", "matthias", "reiner", "stefan", "tim"]),
    ("el", "F", &["afroditi"]),
    ("el", "M", &["nikos"]),
    ("en-GB", "F", &["abigail", "amy", "amy1", "amy3", "amy4", "audrey", "bridget", "caitlin", "caitlin1", "catherine", "claire", "deepa", "elizabeth", "emma", "emma2", "fiona", "grace", "heather", "heather1", "jess", "jess1", "karen", "kate1", "katev3", "kirsty", "kirsty1", "lakshmi", "lauren1", "lisa1", "lucy", "mairi", "mairi1", "mairi2", "matilda", "mieke", "millie", "moira", "mona", "nicole", "olivia", "pixie", "queenelizabeth", "rachel", "raveena", "rhona", "rosie", "samantha", "sangeeta", "sarah", "sarah1", "serena", "sue", "sue1", "tessa", "veena"]),
    ("en-GB", "M", &["alan", "andrew", "andrew1", "arno", "brian", "brian1", "charles", "charlie", "daniel", "demon", "dodo", "gavin", "giles", "giles1", "goblin", "graham", "hugh", "jack", "jack1", "jackson", "lauren", "lawrence", "lee", "liam", "luke", "nizareng", "oliver", "olivia1", "peter", "peterhappy", "petersad", "prashant", "richard", "robot", "russell", "sean", "sebastian", "simon", "stuart", "stuart1", "tyler", "william", "william1"]),
    ("en-US", "F", &["allison", "allison1", "allison2", "allisonv3", "amy2", "ashley", "belle", "beth", "brenda", "callie", "callieq", "carolyn", "carolyn1", "chloe", "claire1", "crystal", "diane", "duchess", "ella", "emily", "emma1", "evilgenius", "hannah", "hannah1", "isabella", "isabella1", "ivy", "ivy1", "jennifer", "jerseygirl", "jill", "joanna", "julie", "karen1", "kate", "katherine", "katherine1", "katie", "kayla", "kendra", "kendra1", "kenny", "kimberly", "kimberly1", "laura2", "layo", "linda", "linda1", "lisa", "lisav3", "maya", "megan", "megan1", "nelly", "princess", "robot1", "salli", "samantha1", "sharon", "shygirl", "susan", "susan1", "tamika", "tracy", "valeria1", "vixen"]),
    ("en-US", "M", &["adam", "adam1", "andy", "andy1", "charlie1", "conrad", "dallas", "damien", "dave", "david", "designerdave", "diesel", "dog", "duncan", "emilio1", "eric", "frank", "frenchfry", "ghost", "gregory", "james", "jason", "jerkface", "joey", "joey1", "jordan", "jordan1", "josh", "justin", "justin1", "kenneth", "kevin", "kidaroo", "matthew", "matthew1", "micah", "michael", "michaelv3", "mike", "nathan", "nathan1", "paul", "ransomnote", "rich", "robin", "rod", "ryan", "saul", "scott", "shouty", "skippy", "steven", "steven1", "tom", "tophat", "walter", "warrenpeas", "whispery", "will", "willbadguy", "willfromafar", "willhappy", "william2", "willlittlecreature", "willoldman", "willsad", "willupclose", "wiseguy", "zach"]),
    ("eo", "M", &["ludoviko"]),
    ("es", "F", &["alejandra", "ana", "ana1", "carmen1", "conchita", "esperanza", "francisca", "gloria", "ines1", "leonor", "lola", "maria", "marta", "penélope", "rosa", "rosa1", "sara", "sara1", "soledad", "valeria", "violeta", "ximena"]),
    ("es", "M", &["alberto", "antonio", "carlos", "diego", "emilio", "enrique", "enrique1", "enriquev3", "francisco", "jorge", "juan", "manuel", "miguel", "miguel1", "rodrigo"]),
    ("fi", "F", &["milla"]),
    ("fi", "M", &["marko"]),
    ("fr", "F", &["celine", "chantal", "charlotte", "chloe1", "florence", "florence1", "florence2", "isabelle", "jolie", "juliette", "laurent", "mathieu", "nicole1", "nicole2", "renee", "reneev3", "roxane", "suzanne", "suzanne1"]),
    ("fr", "M", &["alain", "bernard", "jean-pierre", "laurent1", "leo", "louis", "olivier", "pierre"]),
    ("gd", "F", &["ceitidh", "ceitidh1"]),
    ("gl", "F", &["carmela", "peig", "peig1"]),
    ("is", "F", &["dora"]),
    ("is", "M", &["karl"]),
    ("it", "F", &["carla", "elisa", "federica", "giulia", "laura", "laura1", "paola", "silvana", "valentina", "vittoria"]),
    ("it", "M", &["giorgio", "luca", "marcello", "matteo", "raffaele", "roberto"]),
    ("ja", "F", &["haruka", "hikari", "misaki", "sayaka", "yuki", "yuki1"]),
    ("ja", "M", &["ryo", "show", "takeru"]),
    ("ko", "F", &["dayoung", "hyeryun", "hyuna", "jimin", "sena", "yumi", "yura"]),
    ("ko", "M", &["jihun", "junwoo"]),
    ("nb", "F", &["liv"]),
    ("nl", "F", &["ada", "ada1", "lotte", "saskia"]),
    ("nl", "M", &["ruben", "willem"]),
    ("no", "F", &["vilde"]),
    ("no", "M", &["henrik"]),
    ("pl", "F", &["ewa", "maja", "pola", "pola1", "zosia"]),
    ("pl", "M", &["jacek", "jan", "krzysztof"]),
    ("pt", "F", &["amalia", "helena", "ines", "ines2", "lucia", "lucia1", "vitoria"]),
    ("pt", "M", &["cristiano", "eusebio", "gabriel", "gabriel1", "rafael", "ricardo"]),
    ("ro", "F", &["carmen", "daria", "daria1", "ioana"]),
    ("ru", "F", &["avrora", "avrora1", "olga", "tatyana"]),
    ("ru", "M", &["dmitri", "maxim", "vlad"]),
    ("sv", "F", &["annika", "astrid", "ylva", "ylva1"]),
    ("sv", "M", &["sven"]),
    ("th", "F", &["somsi"]),
    ("th", "M", &["sarawut"]),
    ("tr", "F", &["filiz", "selin", "zeynep"]),
    ("tr", "M", &["kerem"]),
    ("va", "F", &["empar"]),
    ("zh", "F", &["hui", "kayan", "linlin", "lisheng", "mailin", "yafang"]),
    ("zh", "M", &["kaho", "kiang", "liang"]),
];

/// Map a legacy voice id to the original voice if it can still be heard, and
/// otherwise to an espeak-ng voice name. Unknown ids fall back to
/// American English male, the studio's default narrator.
pub fn map_legacy_voice(id: &str) -> String {
    let base = id.strip_suffix("_legacy").unwrap_or(id).to_ascii_lowercase();
    for (lang, gender, ids) in LEGACY_VOICES {
        if ids.iter().any(|v| *v == base) {
            return crate::online_voices::online_for_legacy(&base, lang)
                .map_or_else(|| espeak_voice(lang, gender), |v| v.id());
        }
    }
    "en-us".to_string()
}

fn espeak_voice(lang: &str, gender: &str) -> String {
    let lang = match lang {
        "gd" => "en-gb-scotland",
        "va" => "ca",
        "nb" => "no",
        other => other,
    };
    // espeak-ng voice names are lower case (`en-us`, `en-gb`).
    let lang = lang.to_ascii_lowercase();
    if gender == "F" {
        format!("{lang}+f2")
    } else {
        lang
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_known_voices() {
        assert_eq!(map_legacy_voice("kenneth"), "en-us");
        assert_eq!(map_legacy_voice("jennifer"), "jennifer@readloud.net");
        assert_eq!(map_legacy_voice("charlie_legacy"), "en-gb");
        assert_eq!(map_legacy_voice("daniel"), "en-gb");
        assert_eq!(map_legacy_voice("katrin"), "de+f2");
        assert_eq!(map_legacy_voice("nonexistent"), "en-us");
    }
}