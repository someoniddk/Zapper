//! Voices of the classic studio that can still be heard.
//!
//! GoAnimate rented its voices from several companies. Some still offer them on
//! public demo pages. The list comes from Wrapper: Offline's `tts` folder, without
//! the services that need an account or no longer answer (Cepstral's page stopped
//! producing sound before December 2026).

use Service::{CereProc, Nuance, ReadLoud};

/// The website that speaks a voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    /// Ivona's voices: Joey, Salli, Ivy, Eric and friends.
    ReadLoud,
    CereProc,
    Nuance,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            ReadLoud => "readloud.net",
            CereProc => "cereproc.com",
            Nuance => "codefactoryglobal.com",
        }
    }

    /// The longest line it accepts, in characters.
    pub fn limit(self) -> usize {
        match self {
            ReadLoud => 5000,
            CereProc => 500,
            Nuance => 380,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct OnlineVoice {
    pub service: Service,
    pub name: &'static str,
    /// What the service calls it.
    pub arg: &'static str,
    pub language: &'static str,
    pub country: &'static str,
    pub gender: &'static str,
}

const fn voice(
    service: Service,
    name: &'static str,
    arg: &'static str,
    language: &'static str,
    country: &'static str,
    gender: &'static str,
) -> OnlineVoice {
    OnlineVoice { service, name, arg, language, country, gender }
}

impl OnlineVoice {
    /// How projects refer to it, such as `joey@readloud.net`.
    pub fn id(&self) -> String {
        format!("{}@{}", self.name.to_lowercase(), self.service.name())
    }

    /// The espeak-ng voice that stands in when the service cannot be reached.
    pub fn stand_in(&self) -> String {
        let language = match (self.language, self.country) {
            ("en", "US") => "en-us",
            ("en", _) => "en-gb",
            ("es", "MX" | "US") => "es-419",
            ("pt", "BR") => "pt-br",
            ("no", _) => "nb",
            ("zh", _) => "cmn",
            // Peig speaks Irish; the old list says Galician.
            ("gl", _) => "ga",
            (other, _) => other,
        };
        match self.gender {
            "F" => format!("{language}+f2"),
            _ => language.to_string(),
        }
    }

    /// The language as people know it.
    pub fn language_name(&self) -> &'static str {
        match (self.language, self.country) {
            ("en", "US") => "English (US)",
            ("en", "AU") => "English (Australian)",
            ("en", "IE") => "English (Irish)",
            ("en", "CY") => "English (Welsh)",
            ("en", _) => "English (UK)",
            ("es", "ES") => "Spanish",
            ("es", _) => "Spanish (Latin America)",
            ("fr", "CA") => "French (Canada)",
            ("fr", _) => "French",
            ("pt", "BR") => "Portuguese (Brazil)",
            ("pt", _) => "Portuguese",
            ("de", "AT") => "German (Austria)",
            ("de", _) => "German",
            ("pl", _) => "Polish",
            ("it", _) => "Italian",
            ("nl", _) => "Dutch",
            ("ru", _) => "Russian",
            ("sv", _) => "Swedish",
            ("da", _) => "Danish",
            ("gd", _) => "Scottish Gaelic",
            ("ro", _) => "Romanian",
            ("gl", _) => "Irish",
            ("ca", _) => "Catalan",
            ("ja", _) => "Japanese",
            ("tr", _) => "Turkish",
            ("no", _) => "Norwegian",
            ("is", _) => "Icelandic",
            ("zh", _) => "Chinese",
            (other, _) => other,
        }
    }
}

pub fn online_voice(id: &str) -> Option<&'static OnlineVoice> {
    let (name, service) = id.split_once('@')?;
    ONLINE_VOICES
        .iter()
        .find(|v| v.service.name() == service && v.name.to_lowercase() == name)
}

/// The voice a classic movie asks for, if it can still be heard.
pub(crate) fn online_for_legacy(id: &str, language: &str) -> Option<&'static OnlineVoice> {
    // A digit tells apart voices of the same name.
    let name = id.trim_end_matches(|c: char| c.is_ascii_digit());
    ONLINE_VOICES.iter().find(|v| {
        let own = v.name.split(" (").next().unwrap_or(v.name);
        own.eq_ignore_ascii_case(name) && language.get(..2) == Some(v.language)
    })
}

#[rustfmt::skip]
pub const ONLINE_VOICES: &[OnlineVoice] = &[
    voice(ReadLoud, "Eric", "/english/american/3-male-voice-eric.html", "en", "US", "M"),
    voice(ReadLoud, "Jennifer", "/english/american/28-female-voice-jennifer.html", "en", "US", "F"),
    voice(ReadLoud, "Skippy", "/english/american/49-funny-toy-voice-skippy-the-chipmunk.html", "en", "US", "M"),
    voice(ReadLoud, "Ivy", "/english/american/25-child-s-girl-voice-ivy.html", "en", "US", "F"),
    voice(ReadLoud, "Joey", "/english/american/29-male-voice-joey.html", "en", "US", "M"),
    voice(ReadLoud, "Brian", "/english/british/1-male-voice-brian.html", "en", "GB", "M"),
    voice(ReadLoud, "Kimberly", "/english/american/33-female-voice-kimberly.html", "en", "US", "F"),
    voice(ReadLoud, "Kendra", "/english/american/32-female-voice-kendra.html", "en", "US", "F"),
    voice(ReadLoud, "Amy", "/english/british/5-male-voice-amy.html", "en", "GB", "F"),
    voice(ReadLoud, "Emma", "/english/british/17-female-voice-emma.html", "en", "GB", "F"),
    voice(ReadLoud, "Justin", "/english/american/30-child-s-boy-voice-justin.html", "en", "US", "M"),
    voice(ReadLoud, "Filiz", "/turkish/20-kad%C4%B1n-sesi-filiz.html", "tr", "TR", "F"),
    voice(ReadLoud, "Salli", "/english/american/2-girl-s-voice-sally.html", "en", "US", "F"),
    voice(ReadLoud, "Giorgio", "/italian/22-voce-maschile-giorgio.html", "it", "IT", "M"),
    voice(ReadLoud, "Carla", "/italian/8-voce-femminile-carla.html", "it", "IT", "F"),
    voice(ReadLoud, "Ricardo", "/portuguese/brasilian/46-voz-masculina-ricardo.html", "pt", "BR", "M"),
    voice(ReadLoud, "Marlene", "/german/39-frauenstimme-marlene.html", "de", "DE", "F"),
    voice(ReadLoud, "Russell", "/english/australian/48-male-voice-russell.html", "en", "AU", "M"),
    voice(ReadLoud, "Conchita", "/spanish/castilian/14-voz-femenina-conchita.html", "es", "ES", "F"),
    voice(ReadLoud, "Enrique", "/spanish/castilian/18-voz-masculina-enrique.html", "es", "ES", "M"),
    voice(ReadLoud, "Mathieu", "/french/40-voix-masculine-mathieu.html", "fr", "FR", "M"),
    voice(ReadLoud, "Hans", "/german/24-mannerstimme-hans.html", "de", "DE", "M"),
    voice(ReadLoud, "Geraint", "/english/welsh/21-male-voice-geraint.html", "en", "CY", "M"),
    voice(ReadLoud, "Nicole", "/english/australian/43-female-voice-nicole.html", "en", "AU", "F"),
    voice(ReadLoud, "Tatyana", "/russian/50-zhenskiy-golos-tatyana.html", "ru", "RU", "F"),
    voice(ReadLoud, "Gwyneth", "/english/welsh/23-female-voice-gwyneth.html", "en", "CY", "F"),
    voice(ReadLoud, "Ruben", "/dutch/47-mannelijke-stem-ruben.html", "nl", "NL", "M"),
    voice(ReadLoud, "Cristiano", "/portuguese/15-voz-masculina-cristiano.html", "pt", "PT", "M"),
    voice(ReadLoud, "Astrid", "/swedish/10-kvinnlig-rost-astrid.html", "sv", "SE", "F"),
    voice(ReadLoud, "Maja", "/polish/38-kobiecy-glos-maja.html", "pl", "PL", "F"),
    voice(ReadLoud, "Chantal", "/french/canadian/13-voix-de-femme-chantal.html", "fr", "CA", "F"),
    voice(ReadLoud, "Mads", "/danish/37-mandlig-stemme-mads.html", "da", "DK", "M"),
    voice(ReadLoud, "Jacek", "/polish/26-meski-glos-jacek.html", "pl", "PL", "M"),
    voice(ReadLoud, "Lotte", "/dutch/36-vrouwelijke-stem-lotte.html", "nl", "NL", "F"),
    voice(ReadLoud, "Naja", "/danish/42-kvinde-stemme-naja.html", "da", "DK", "F"),
    voice(ReadLoud, "Jan", "/polish/27-meski-glos-jan.html", "pl", "PL", "M"),
    voice(ReadLoud, "Liv", "/norwegian/34-kvinne-stemme-liv.html", "no", "NO", "F"),
    voice(ReadLoud, "Agnieszka", "/polish/9-kobiecy-glos-agnieszka.html", "pl", "PL", "F"),
    voice(ReadLoud, "Karl", "/icelandic/31-male-rodd-karl.html", "is", "IS", "M"),
    voice(ReadLoud, "Ewa", "/polish/19-kobiecy-glos-ewa.html", "pl", "PL", "F"),
    voice(CereProc, "Ada", "Ada", "nl", "NL", "F"),
    voice(CereProc, "Ada (CereWave)", "Ada-CereWave", "nl", "NL", "F"),
    voice(CereProc, "Adam", "Adam", "en", "US", "M"),
    voice(CereProc, "Adam (CereWave)", "Adam-CereWave", "en", "US", "M"),
    voice(CereProc, "Alex", "Alex", "de", "DE", "M"),
    voice(CereProc, "Alex (CereWave)", "Alex-CereWave", "de", "DE", "M"),
    voice(CereProc, "Amy", "Amy", "en", "GB", "F"),
    voice(CereProc, "Amy (CereWave)", "Amy-CereWave", "en", "GB", "F"),
    voice(CereProc, "Ana", "Ana", "es", "US", "F"),
    voice(CereProc, "Ana (CereWave)", "Ana-CereWave", "es", "US", "F"),
    voice(CereProc, "Andrew", "Andrew", "en", "GB", "M"),
    voice(CereProc, "Andrew (CereWave)", "Andrew-CereWave", "en", "GB", "M"),
    voice(CereProc, "Andy", "Andy", "en", "US", "M"),
    voice(CereProc, "Andy (CereWave)", "Andy-CereWave", "en", "US", "M"),
    voice(CereProc, "Avrora", "Avrora", "ru", "RU", "F"),
    voice(CereProc, "Avrora (CereWave)", "Avrora-CereWave", "ru", "RU", "F"),
    voice(CereProc, "Caitlin", "Caitlin", "en", "IE", "F"),
    voice(CereProc, "Caitlin (CereWave)", "Caitlin-CereWave", "en", "IE", "F"),
    voice(CereProc, "Carolyn", "Carolyn", "en", "US", "F"),
    voice(CereProc, "Carolyn (CereWave)", "Carolyn-CereWave", "en", "US", "F"),
    voice(CereProc, "Ceitidh", "Ceitidh", "gd", "GB", "F"),
    voice(CereProc, "Ceitidh (CereWave)", "Ceitidh-CereWave", "gd", "GB", "F"),
    voice(CereProc, "Claire", "Claire", "en", "GB", "F"),
    voice(CereProc, "Daria", "Daria", "ro", "RO", "F"),
    voice(CereProc, "Daria (CereWave)", "Daria-CereWave", "ro", "RO", "F"),
    voice(CereProc, "Demon", "Demon", "en", "GB", "M"),
    voice(CereProc, "Florence", "Florence", "fr", "CA", "F"),
    voice(CereProc, "Florence (CereWave)", "Florence-CereWave", "fr", "CA", "F"),
    voice(CereProc, "Gabriel", "Gabriel", "pt", "BR", "M"),
    voice(CereProc, "Gabriel (CereWave)", "Gabriel-CereWave", "pt", "BR", "M"),
    voice(CereProc, "Ghost", "Ghost", "en", "US", "M"),
    voice(CereProc, "Giles", "Giles", "en", "GB", "M"),
    voice(CereProc, "Giles (CereWave)", "Giles-CereWave", "en", "GB", "M"),
    voice(CereProc, "Goblin", "Goblin", "en", "GB", "M"),
    voice(CereProc, "Gudrun", "Gudrun", "de", "DE", "F"),
    voice(CereProc, "Gudrun (CereWave)", "Gudrun-CereWave", "de", "DE", "F"),
    voice(CereProc, "Hannah", "Hannah", "en", "US", "F"),
    voice(CereProc, "Hannah (CereWave)", "Hannah-CereWave", "en", "US", "F"),
    voice(CereProc, "Heather", "Heather", "en", "GB", "F"),
    voice(CereProc, "Heather (CereWave)", "Heather-CereWave", "en", "GB", "F"),
    voice(CereProc, "Isabella", "Isabella", "en", "US", "F"),
    voice(CereProc, "Isabella (CereWave)", "Isabella-CereWave", "en", "US", "F"),
    voice(CereProc, "Jack", "Jack", "en", "GB", "M"),
    voice(CereProc, "Jack (CereWave)", "Jack-CereWave", "en", "GB", "M"),
    voice(CereProc, "Jess", "Jess", "en", "GB", "F"),
    voice(CereProc, "Jess (CereWave)", "Jess-CereWave", "en", "GB", "F"),
    voice(CereProc, "Jordan", "Jordan", "en", "US", "M"),
    voice(CereProc, "Jordan (CereWave)", "Jordan-CereWave", "en", "US", "M"),
    voice(CereProc, "Katherine", "Katherine", "en", "US", "F"),
    voice(CereProc, "Katherine (CereWave)", "Katherine-CereWave", "en", "US", "F"),
    voice(CereProc, "Kirsty", "Kirsty", "en", "GB", "F"),
    voice(CereProc, "Kirsty (CereWave)", "Kirsty-CereWave", "en", "GB", "F"),
    voice(CereProc, "Laura", "Laura", "it", "IT", "F"),
    voice(CereProc, "Laura (CereWave)", "Laura-CereWave", "it", "IT", "F"),
    voice(CereProc, "Lauren", "Lauren", "en", "GB", "F"),
    voice(CereProc, "Lauren (CereWave)", "Lauren-CereWave", "en", "GB", "M"),
    voice(CereProc, "Laurent", "Laurent", "fr", "FR", "M"),
    voice(CereProc, "Laurent (CereWave)", "Laurent-CereWave", "fr", "FR", "F"),
    voice(CereProc, "Leopold", "Leopold", "de", "AT", "M"),
    voice(CereProc, "Leopold (CereWave)", "Leopold-CereWave", "de", "AT", "M"),
    voice(CereProc, "Lucia", "Lucia", "pt", "PT", "F"),
    voice(CereProc, "Lucia (CereWave)", "Lucia-CereWave", "pt", "PT", "F"),
    voice(CereProc, "Mailin (CereWave)", "Mailin-CereWave", "zh", "CN", "F"),
    voice(CereProc, "Mairi", "Mairi", "en", "GB", "F"),
    voice(CereProc, "Mairi (CereWave)", "Mairi-CereWave", "en", "GB", "F"),
    voice(CereProc, "Megan", "Megan", "en", "US", "F"),
    voice(CereProc, "Megan (CereWave)", "Megan-CereWave", "en", "US", "F"),
    voice(CereProc, "Nathan", "Nathan", "en", "US", "M"),
    voice(CereProc, "Nathan (CereWave)", "Nathan-CereWave", "en", "US", "M"),
    voice(CereProc, "Nicole", "Nicole", "fr", "FR", "F"),
    voice(CereProc, "Nicole (CereWave)", "Nicole-CereWave", "fr", "FR", "F"),
    voice(CereProc, "Peig", "Peig", "gl", "IE", "F"),
    voice(CereProc, "Peig (CereWave)", "Peig-CereWave", "gl", "IE", "F"),
    voice(CereProc, "Pixie", "Pixie", "en", "GB", "F"),
    voice(CereProc, "Pola", "Pola", "pl", "PL", "F"),
    voice(CereProc, "Pola (CereWave)", "Pola-CereWave", "pl", "PL", "F"),
    voice(CereProc, "Rita", "Rita", "ca", "ES", "F"),
    voice(CereProc, "Rita (CereWave)", "Rita-CereWave", "ca", "ES", "F"),
    voice(CereProc, "Robot", "Robot", "en", "GB", "M"),
    voice(CereProc, "Sara", "Sara", "es", "ES", "F"),
    voice(CereProc, "Sara (CereWave)", "Sara-CereWave", "es", "ES", "F"),
    voice(CereProc, "Sarah", "Sarah", "en", "GB", "F"),
    voice(CereProc, "Sarah (CereWave)", "Sarah-CereWave", "en", "GB", "F"),
    voice(CereProc, "Stuart", "Stuart", "en", "GB", "M"),
    voice(CereProc, "Stuart (CereWave)", "Stuart-CereWave", "en", "GB", "M"),
    voice(CereProc, "Sue", "Sue", "en", "GB", "F"),
    voice(CereProc, "Sue (CereWave)", "Sue-CereWave", "en", "GB", "F"),
    voice(CereProc, "Suzanne", "Suzanne", "fr", "FR", "F"),
    voice(CereProc, "Suzanne (CereWave)", "Suzanne-CereWave", "fr", "FR", "F"),
    voice(CereProc, "William", "William", "en", "GB", "M"),
    voice(CereProc, "William (CereWave)", "William-CereWave", "en", "GB", "M"),
    voice(CereProc, "Ylva", "Ylva", "sv", "SE", "F"),
    voice(CereProc, "Ylva (CereWave)", "Ylva-CereWave", "sv", "SE", "F"),
    voice(CereProc, "Yuki", "Yuki", "ja", "JP", "F"),
    voice(CereProc, "Yuki (CereWave)", "Yuki-CereWave", "ja", "JP", "F"),
    voice(Nuance, "Ava", "Ava-ml", "en", "US", "F"),
    voice(Nuance, "Evan", "Evan", "en", "US", "M"),
    voice(Nuance, "Joelle", "Joelle", "en", "US", "F"),
    voice(Nuance, "Nathan", "Nathan", "en", "US", "M"),
    voice(Nuance, "Noelle", "Noelle", "en", "US", "F"),
    voice(Nuance, "Zoe", "Zoe-ml", "en", "US", "F"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_voice_is_found_by_its_own_id() {
        for v in ONLINE_VOICES {
            let found = online_voice(&v.id()).expect("known");
            assert_eq!((found.service, found.arg), (v.service, v.arg), "{}", v.id());
        }
        assert!(online_voice("en-us+f2").is_none());
    }

    #[test]
    fn classic_names_find_their_voice() {
        let id = |name, language| online_for_legacy(name, language).map(OnlineVoice::id);
        assert_eq!(id("joey", "en-US").as_deref(), Some("joey@readloud.net"));
        assert_eq!(id("sarah1", "en-GB").as_deref(), Some("sarah@cereproc.com"));
        assert_eq!(id("kidaroo", "en-US"), None);
    }
}
