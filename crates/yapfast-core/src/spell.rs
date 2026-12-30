//! Checks the spelling of what is written, here on the computer: which words
//! of a message are checked, the dictionaries offered, and what a misspelt
//! word could have been. The dictionaries are Hunspell's: the system's own
//! where it has them, else LibreOffice's, fetched once by the window and kept
//! in the data folder. No text ever leaves the computer for this.

use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use sha2::{Digest, Sha256};

/// LibreOffice's dictionaries, at the commit whose files the digests in
/// [`OFFERED`] are of.
const SOURCE: &str = "https://raw.githubusercontent.com/LibreOffice/dictionaries/79195b017e6d70151337856c59e7d13d311d6630/";
/// Where the data folder keeps the dictionaries fetched.
const FOLDER: &str = "dictionaries";
/// Where Linux distributions put theirs.
const SYSTEM: [&str; 3] = [
    "/usr/share/hunspell",
    "/usr/share/myspell",
    "/usr/share/myspell/dicts",
];
/// The most a system's own dictionary file may be, to be read whole.
const SYSTEM_LIMIT: u64 = 32 * 1024 * 1024;
/// The most corrections offered for a word, as Chromium offers Discord.
pub const CORRECTIONS: usize = 5;
/// The longest word checked, and the most words whose answer is remembered.
const LONGEST: usize = 64;
const REMEMBERED: usize = 8192;

/// The letters a language is written in. A word is only checked against
/// dictionaries of its own script, so English beside Russian is no mistake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Latin,
    Greek,
    Cyrillic,
    Hebrew,
    Arabic,
    Devanagari,
}

impl Script {
    fn of(letter: char) -> Option<Self> {
        Some(match letter {
            'A'..='Z' | 'a'..='z' | '\u{aa}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' => Self::Latin,
            '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => Self::Greek,
            '\u{400}'..='\u{52f}' => Self::Cyrillic,
            '\u{590}'..='\u{5ff}' => Self::Hebrew,
            '\u{600}'..='\u{6ff}' | '\u{750}'..='\u{77f}' => Self::Arabic,
            '\u{900}'..='\u{97f}' => Self::Devanagari,
            _ => return None,
        })
    }
}

/// One of a dictionary's two files: how large it is, and its digest.
#[derive(Debug)]
struct Part {
    ending: &'static str,
    size: u64,
    sha256: &'static str,
}

/// A language whose spelling can be checked.
#[derive(Debug)]
pub struct Offered {
    /// Its code, as the system's dictionaries are named (`nl_NL`).
    pub code: &'static str,
    /// Its name, in itself.
    pub name: &'static str,
    script: Script,
    path: &'static str,
    parts: [Part; 2],
}

const fn offer(
    code: &'static str,
    name: &'static str,
    script: Script,
    path: &'static str,
    aff: (u64, &'static str),
    dic: (u64, &'static str),
) -> Offered {
    Offered {
        code,
        name,
        script,
        path,
        parts: [
            Part {
                ending: "aff",
                size: aff.0,
                sha256: aff.1,
            },
            Part {
                ending: "dic",
                size: dic.0,
                sha256: dic.1,
            },
        ],
    }
}

/// The languages offered, by name; LibreOffice's Arabic, Danish and Turkish
/// dictionaries are ones the checker can't read yet.
pub static OFFERED: &[Offered] = &[
    offer(
        "en_US",
        "English (US)",
        Script::Latin,
        "en/en_US",
        (
            3205,
            "e746c882dd6f303c2c46e7452804b9201115a6942cfeb15f18f8edf774d2e24e",
        ),
        (
            551762,
            "f0b1a234bd178bdd01875b2a392a9647f888b8fe879f79c52aae62c2759b3647",
        ),
    ),
    offer(
        "en_GB",
        "English (UK)",
        Script::Latin,
        "en/en_GB",
        (
            44158,
            "0fd6ed120ef28957847d98ba5149b117e27116cf81b5aa36208453f6755a36fd",
        ),
        (
            1230571,
            "04e90f34f5263bf26780e9c4a442e9ad16584e227af49ddd1b3b21b01df5b29c",
        ),
    ),
    offer(
        "id_ID",
        "Bahasa Indonesia",
        Script::Latin,
        "id/id_ID",
        (
            15274,
            "c625d5b237a489c452cf1f9c666600103e8093667dff89e7030a24217995dc79",
        ),
        (
            453700,
            "775ff17a52801f3d2ee80120952fb44cc9bac6c3cf61740de775e439851a5803",
        ),
    ),
    offer(
        "ca_ES",
        "Català",
        Script::Latin,
        "ca/dictionaries/ca",
        (
            52471,
            "abcca353b16af2d91be51d68899f47e5076a47489d08f696717fbac44074ddb8",
        ),
        (
            3086130,
            "4838bb46776f5d82a3823aa7abb17cd00b9dc0c301d1b6d002e1ab6558fa07ca",
        ),
    ),
    offer(
        "cs_CZ",
        "Čeština",
        Script::Latin,
        "cs_CZ/cs_CZ",
        (
            111575,
            "7ecb20620ecd46ebd9c36f3f33e69dd4eda385cba5b2bb4e6bc396d910e297f7",
        ),
        (
            3656362,
            "d8e8c88c006fdae72dac8c85df11b0c99a773e05a4ab0fcbe92244876668ca74",
        ),
    ),
    offer(
        "de_DE",
        "Deutsch",
        Script::Latin,
        "de/de_DE_frami",
        (
            19067,
            "646bf3333ac69c23e9d794533ee5241d6f755c359e8fe10a648f87613743d594",
        ),
        (
            4356903,
            "4ca3c958b0e5545910999bc246f668840bf8ede3df8e5e6790d05edd5a586c38",
        ),
    ),
    offer(
        "et_EE",
        "Eesti",
        Script::Latin,
        "et_EE/et_EE",
        (
            236336,
            "2fa53b7853762ec8c63ffa14b2d96d23433e3f2c2d3d218ad7c2461673099f95",
        ),
        (
            4383841,
            "cd1378434aefeaa8a31f49369dbf71caf4e6340badb5c2cf7a55820933ed4f13",
        ),
    ),
    offer(
        "es_ES",
        "Español",
        Script::Latin,
        "es/es_ES",
        (
            169202,
            "e73a9bf8e1383f4986a5dc9e2fbed49371c0c61f511c626d15586bd433c1cad9",
        ),
        (
            715989,
            "6975dddec3d5d2c676069537bc67b4b5f786c65c5d4cf6703a82acf779ac9ec1",
        ),
    ),
    offer(
        "fr_FR",
        "Français",
        Script::Latin,
        "fr_FR/dictionaries/fr",
        (
            199870,
            "c176610cd5dc4846806a65ddd029f422d87978bf58f224aa44222662a16a2de5",
        ),
        (
            1236490,
            "b78a868e31dd6e373b6c3217969afb898a9acde828a5e7ef97308da42218c88c",
        ),
    ),
    offer(
        "hr_HR",
        "Hrvatski",
        Script::Latin,
        "hr_HR/hr_HR",
        (
            95802,
            "b33461b41ec30851f901af70dc44a2be6d3ad90196ff2d5b01e60695d8182465",
        ),
        (
            731819,
            "9c517653968a69389ee240b658b12c9db3ea00ce5415086ab76ade5a725e469d",
        ),
    ),
    offer(
        "it_IT",
        "Italiano",
        Script::Latin,
        "it_IT/it_IT",
        (
            70054,
            "951afaa19272f13555b8823e8bcf9ccf78f8fe1a07835bdfb912ab3e4d537c2b",
        ),
        (
            1295083,
            "bae1e3501dcd2a923669592493b3fde6c02aae7c7aab83bf5e5b49077e73dd64",
        ),
    ),
    offer(
        "lv_LV",
        "Latviešu",
        Script::Latin,
        "lv_LV/lv_LV",
        (
            130475,
            "a11f646c6905d6c96f3218ada4a6cf84129c9e6169720ac1a17f1707940a2890",
        ),
        (
            1844831,
            "bf7d054e28bc5e44df19410f3ed9d5fd8d6a4d8c051676650388c4e8d65c3148",
        ),
    ),
    offer(
        "lt_LT",
        "Lietuvių",
        Script::Latin,
        "lt_LT/lt",
        (
            99714,
            "79c6f8304490d1c8b27ec93e509b2f635d9bb21d45a2d41c15162b18c8ff897c",
        ),
        (
            1181184,
            "a751750b040623cf408cf1a3b6f6336141b55ac9519e54068dbeaa52eb395ccd",
        ),
    ),
    offer(
        "hu_HU",
        "Magyar",
        Script::Latin,
        "hu_HU/hu_HU",
        (
            2316267,
            "f3a2748dd535cfde2142ab17d0f7f8e4787b03fb25a60829c69ac8d493db4802",
        ),
        (
            1786144,
            "97293d670ad4a3b8e7eebef7e25c6e8e939b914c64b6b4672b2bf416b768f990",
        ),
    ),
    offer(
        "nl_NL",
        "Nederlands",
        Script::Latin,
        "nl_NL/nl_NL",
        (
            46557,
            "f0233d4f721f4661cf5f4d05ed2739549322bf3b6b66764b55a38257e1e16e6f",
        ),
        (
            2488246,
            "bc28af45307700a9927ad5719184da44dfd7eed4f707b8c1477f6d8a21b586a6",
        ),
    ),
    offer(
        "nb_NO",
        "Norsk bokmål",
        Script::Latin,
        "no/nb_NO",
        (
            17382,
            "b9e828538222b3580d8adb4660d5bae9bc1fbe42e7c21fd3e01970efed96b4f8",
        ),
        (
            9336265,
            "aadaf9ea6b437b4edada54a2084e1c8dc00029addc6dfb4e15637f8e798dacc1",
        ),
    ),
    offer(
        "pl_PL",
        "Polski",
        Script::Latin,
        "pl_PL/pl_PL",
        (
            257542,
            "82973651651aa930335c865b339b98db376ca3dbf3a661b70b9eeb71fdf41dca",
        ),
        (
            5252096,
            "c0848440599eb88e5aca500418d5f389e562ec2c157b63dbe39d354658ffba49",
        ),
    ),
    offer(
        "pt_BR",
        "Português (Brasil)",
        Script::Latin,
        "pt_BR/pt_BR",
        (
            979792,
            "21d8ad2a769a60e17e2b5ea4ef11d4d593a58b9e2a82d642ef82d6a4c5523865",
        ),
        (
            4477695,
            "a38bfb26b68ece2834e79fe83e48d5792652970ace12db89d1b9674bf9933183",
        ),
    ),
    offer(
        "pt_PT",
        "Português (Portugal)",
        Script::Latin,
        "pt_PT/pt_PT",
        (
            95089,
            "975a209fcc892cb382fa5f34a28c391a39668661ce373ae071287809c5fcae24",
        ),
        (
            1485977,
            "e29ba2d7aa8a2ad43e9cb46ac6473064b661545c87002aea90e18899d98d3cc9",
        ),
    ),
    offer(
        "ro_RO",
        "Română",
        Script::Latin,
        "ro/ro_RO",
        (
            55195,
            "0c83a02f0ac5202c068e60e1aef5ce99e13d7f6c92ae8e68ca8b9e06829edfd1",
        ),
        (
            2202394,
            "c26a9356f598a0ae89e7be650f6bdd9ba70acce66b41d7ab14c0c68639b6ed33",
        ),
    ),
    offer(
        "sk_SK",
        "Slovenčina",
        Script::Latin,
        "sk_SK/sk_SK",
        (
            225271,
            "af67bbe8ea9dea74968ec01acd266b3f74177ca087ee6eb7898c576e0aef7a3d",
        ),
        (
            3362212,
            "3e3dbd5c6af8431a3a47652c69692f3f86d0cd82deb4418e49a057a33ef56063",
        ),
    ),
    offer(
        "sl_SI",
        "Slovenščina",
        Script::Latin,
        "sl_SI/sl_SI",
        (
            14730,
            "3cb3e84824959928c8004e07b37b9d2bcb84176095f514e134f006dbb14a0beb",
        ),
        (
            2967766,
            "e157aabf1a20d21f639d04cf79f019ff1a3eb623c6780a726ffa4293787fa0ab",
        ),
    ),
    offer(
        "sv_SE",
        "Svenska",
        Script::Latin,
        "sv_SE/dictionaries/sv_SE",
        (
            18582,
            "97fc1a3cd998f62ba48366ac13398b919a17e991cb69115fa60bb861093406b9",
        ),
        (
            3938932,
            "bd44b19cd8c061fb1d2504dc676adc3a68d41a866c99d10c8163fc396049fcad",
        ),
    ),
    offer(
        "vi_VN",
        "Tiếng Việt",
        Script::Latin,
        "vi/vi_VN",
        (
            788,
            "b58b31ba3cfbf1c5a3730f2cceb8652604180770020f291d2cf6c6fecc9721f4",
        ),
        (
            39852,
            "21d59c8385d2ac8d708bc5dfe83b62753d7769a8b2c9c38d319ce5c57bfba0c7",
        ),
    ),
    offer(
        "el_GR",
        "Ελληνικά",
        Script::Greek,
        "el_GR/el_GR",
        (
            15647,
            "868dfe13ad7d34251915a745e44d38542831463d56e60732ba3a5bc1dcca582a",
        ),
        (
            10125390,
            "e5b9b9c2cf05bbc59e03fe302b462dae85968f822f4fc219a8ed2879d6943720",
        ),
    ),
    offer(
        "bg_BG",
        "Български",
        Script::Cyrillic,
        "bg_BG/bg_BG",
        (
            58189,
            "cb6bfc56d6b1e70c812061086d7ec5ad6aaf6d35acd927a035f1cee0188ea477",
        ),
        (
            1566331,
            "416f956a6e8f607565113eafc8bd35a4a5720df28c100b20e023845868b963cb",
        ),
    ),
    offer(
        "ru_RU",
        "Русский",
        Script::Cyrillic,
        "ru_RU/ru_RU",
        (
            71236,
            "38ce7d4af78e211e9bafe4bf7e3d6a2c420591136cb738ec6648f8fdf6524cd7",
        ),
        (
            3473191,
            "f6047416a0204adbecf3a451b874ec8a97ee37e2cbc714466ef04d8dbcc0d6fc",
        ),
    ),
    offer(
        "uk_UA",
        "Українська",
        Script::Cyrillic,
        "uk_UA/uk_UA",
        (
            211759,
            "2219dd15e9802adebc45722c60943b1472640260491af38dd3e43b07e75585e6",
        ),
        (
            8919324,
            "2e5a9e67be63bdb089b3459addb5d71113319d13768e277bcae20f3cc1ad5a93",
        ),
    ),
    offer(
        "he_IL",
        "עברית",
        Script::Hebrew,
        "he_IL/he_IL",
        (
            78883,
            "6caf86b3a545be5614f135d33a48baa244a59aca43f051dda6173d5d9cbc7700",
        ),
        (
            7796259,
            "5f5331f90ed775bd527f6fb7ad1ead9a1b7d8ce46ad640c2387d9d1dc91d3058",
        ),
    ),
    offer(
        "fa_IR",
        "فارسی",
        Script::Arabic,
        "fa_IR/fa-IR",
        (
            5439,
            "cf7cd88fa8658b9c1bae8196b34ee2ff52456f6ce7a44482c1f5063feb6d8768",
        ),
        (
            2575990,
            "314f31e059994f26e8016c834b14dfd10f74834b3f623a6040265b8f2a9dddab",
        ),
    ),
    offer(
        "hi_IN",
        "हिन्दी",
        Script::Devanagari,
        "hi_IN/hi_IN",
        (
            12671,
            "3ab96772dc3d1cdbec4141798efb8b7a091b92c9acbeb5dfd3c4998a5c508302",
        ),
        (
            5004835,
            "1e01f962a02638ef73e3f8de3c44bfd854f7059d31c9fa96cff0b73a2840f9d9",
        ),
    ),
];

/// The offered language with `code`.
pub fn offered(code: &str) -> Option<&'static Offered> {
    OFFERED.iter().find(|language| language.code == code)
}

/// The languages checked until some are chosen: the window's, the system's
/// and English.
pub fn usual() -> Vec<&'static str> {
    let mut usual = Vec::new();
    let system = (!crate::i18n::pinned())
        .then(sys_locale::get_locale)
        .flatten();
    let tags = [
        Some(crate::i18n::language().code().to_owned()),
        system,
        Some("en-US".to_owned()),
    ];
    for tag in tags.into_iter().flatten() {
        if let Some(language) = spoken(&tag)
            && !usual
                .iter()
                .any(|code: &&str| code[..2] == language.code[..2])
        {
            usual.push(language.code);
        }
    }
    usual
}

/// The offered language a system's or a catalog's tag names (`nl`, `nl-BE`,
/// `en_GB.UTF-8`): that very one, or the first of the same language.
fn spoken(tag: &str) -> Option<&'static Offered> {
    let tag = tag.split(['.', '@']).next()?.replace('-', "_");
    let language = tag.split('_').next()?;
    let british = ["en_AU", "en_IE", "en_IN", "en_NZ", "en_ZA"]
        .iter()
        .any(|like| tag.eq_ignore_ascii_case(like));
    let tag = if british { "en_GB" } else { &tag };
    OFFERED
        .iter()
        .find(|offered| offered.code.eq_ignore_ascii_case(tag))
        .or_else(|| {
            OFFERED.iter().find(|offered| {
                offered.code.split('_').next().is_some_and(|code| {
                    code.eq_ignore_ascii_case(language)
                        || language.eq_ignore_ascii_case("no") && code == "nb"
                })
            })
        })
}

/// A dictionary read, ready to check with.
pub struct Dictionary {
    pub code: &'static str,
    script: Script,
    words: spellbook::Dictionary,
}

impl std::fmt::Debug for Dictionary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Dictionary").field(&self.code).finish()
    }
}

impl Offered {
    /// Its files to fetch: each one's address and size.
    pub fn files(&self) -> [(String, u64); 2] {
        self.parts
            .each_ref()
            .map(|part| (format!("{SOURCE}{}.{}", self.path, part.ending), part.size))
    }

    fn kept(&self, root: &Path) -> [PathBuf; 2] {
        self.parts.each_ref().map(|part| {
            root.join(FOLDER)
                .join(format!("{}.{}", self.code, part.ending))
        })
    }

    /// Whether `files` are the very ones offered.
    fn genuine(&self, files: &[Vec<u8>; 2]) -> bool {
        self.parts.iter().zip(files).all(|(part, bytes)| {
            bytes.len() as u64 == part.size
                && Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
                    == part.sha256
        })
    }

    /// The dictionary, if the system has it or it was fetched before.
    pub fn read(&self, root: &Path) -> Option<Dictionary> {
        SYSTEM
            .iter()
            .find_map(|folder| self.read_system(Path::new(folder)))
            .or_else(|| {
                let [aff, dic] = self.kept(root);
                let files = [std::fs::read(aff).ok()?, std::fs::read(dic).ok()?];
                self.genuine(&files).then_some(())?;
                self.parse(&files).ok()
            })
    }

    fn read_system(&self, folder: &Path) -> Option<Dictionary> {
        let file = |ending: &str| {
            let path = folder.join(format!("{}.{ending}", self.code));
            let size = std::fs::metadata(&path).ok()?.len();
            (size <= SYSTEM_LIMIT).then(|| std::fs::read(path).ok())?
        };
        self.parse(&[file("aff")?, file("dic")?]).ok()
    }

    /// Keeps the files fetched in the data folder and reads them, once they
    /// are the very ones offered.
    pub fn keep(&self, root: &Path, files: &[Vec<u8>; 2]) -> Result<Dictionary, String> {
        if !self.genuine(files) {
            return Err(format!("{}'s dictionary isn't the one expected", self.code));
        }
        let dictionary = self.parse(files)?;
        let folder = root.join(FOLDER);
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(&folder)?;
            for (path, bytes) in self.kept(root).iter().zip(files) {
                let mut file = tempfile::NamedTempFile::new_in(&folder)?;
                std::io::Write::write_all(&mut file, bytes)?;
                file.persist(path)?;
            }
            Ok(())
        };
        // Unkept, it is fetched again next time.
        if let Err(error) = write() {
            tracing::warn!("{}'s dictionary wasn't kept: {error}", self.code);
        }
        Ok(dictionary)
    }

    fn parse(&self, [aff, dic]: &[Vec<u8>; 2]) -> Result<Dictionary, String> {
        let encoding = aff
            .split(|byte| *byte == b'\n')
            .map(|line| line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line))
            .find_map(|line| line.strip_prefix(b"SET"))
            .map(|name| String::from_utf8_lossy(name).trim().to_uppercase())
            .unwrap_or_default();
        let words = spellbook::Dictionary::new(&decode(aff, &encoding)?, &decode(dic, &encoding)?)
            .map_err(|error| format!("{}'s dictionary can't be read: {error}", self.code))?;
        Ok(Dictionary {
            code: self.code,
            script: self.script,
            words,
        })
    }
}

/// The upper half of ISO 8859-2 and 8859-7, from 0xA0; `\u{fffd}` where
/// nothing is.
const LATIN_2: &str = "\u{a0}Ą˘Ł¤ĽŚ§¨ŠŞŤŹ\u{ad}ŽŻ°ą˛ł´ľśˇ¸šşťź˝žżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";
const GREEK: &str = "\u{a0}‘’£€₯¦§¨©ͺ«¬\u{ad}\u{fffd}―°±²³΄΅Ά·ΈΉΊ»Ό½ΎΏΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡ\u{fffd}ΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ\u{fffd}";

/// A dictionary file's text, in the encoding its `SET` names.
fn decode(bytes: &[u8], encoding: &str) -> Result<String, String> {
    let half = |table: &str| {
        let table: Vec<char> = table.chars().collect();
        bytes
            .iter()
            .map(|byte| match byte {
                0xa0.. => table[usize::from(byte - 0xa0)],
                _ => char::from(*byte),
            })
            .collect()
    };
    Ok(match encoding {
        "UTF-8" | "UTF8" => String::from_utf8_lossy(bytes)
            .trim_start_matches('\u{feff}')
            .to_owned(),
        "" | "ISO8859-1" => bytes.iter().map(|byte| char::from(*byte)).collect(),
        "ISO8859-15" => bytes
            .iter()
            .map(|byte| match byte {
                0xa4 => '€',
                0xa6 => 'Š',
                0xa8 => 'š',
                0xb4 => 'Ž',
                0xb8 => 'ž',
                0xbc => 'Œ',
                0xbd => 'œ',
                0xbe => 'Ÿ',
                byte => char::from(*byte),
            })
            .collect(),
        "ISO8859-2" => half(LATIN_2),
        "ISO8859-7" => half(GREEK),
        other => return Err(format!("no dictionary is read in {other}")),
    })
}

/// The dictionaries checked with, and this person's own words.
#[derive(Clone, Default)]
pub struct Speller {
    dictionaries: Vec<Arc<Dictionary>>,
    own: BTreeSet<String>,
    /// What was found of the words seen, which a view asks again and again.
    seen: Arc<Mutex<HashMap<String, bool>>>,
}

impl Speller {
    /// The languages checked with now.
    pub fn languages(&self) -> impl Iterator<Item = &'static str> {
        self.dictionaries.iter().map(|dictionary| dictionary.code)
    }

    pub fn is_empty(&self) -> bool {
        self.dictionaries.is_empty()
    }

    pub fn add(&mut self, dictionary: Arc<Dictionary>) {
        self.dictionaries
            .retain(|other| other.code != dictionary.code);
        self.dictionaries.push(dictionary);
        self.seen = Arc::default();
    }

    /// Lets go of the dictionaries whose language `keep` refuses.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.dictionaries.retain(|dictionary| keep(dictionary.code));
        self.seen = Arc::default();
    }

    pub fn set_own(&mut self, own: BTreeSet<String>) {
        self.own = own;
        self.seen = Arc::default();
    }

    /// Where `text` has misspelt words. The word being typed, which ends at
    /// `typing`, isn't one until it's finished.
    pub fn misspelt(&self, text: &str, typing: Option<usize>) -> Vec<Range<usize>> {
        if self.is_empty() {
            return Vec::new();
        }
        words(text)
            .into_iter()
            .filter(|word| Some(word.end) != typing && !self.knows(&text[word.clone()]))
            .collect()
    }

    /// The misspelt word the caret is in or at the edge of.
    pub fn misspelt_at(&self, text: &str, caret: usize) -> Option<Range<usize>> {
        self.misspelt(text, None)
            .into_iter()
            .find(|word| (word.start..=word.end).contains(&caret))
    }

    /// The word of this person's own in `text`, the one nearest the caret.
    pub fn own_in(&self, text: &str, caret: usize) -> Option<Range<usize>> {
        words(text)
            .into_iter()
            .filter(|word| self.own.contains(&plain(&text[word.clone()])))
            .min_by_key(|word| {
                word.start
                    .saturating_sub(caret)
                    .max(caret.saturating_sub(word.end))
            })
    }

    /// What a misspelt word may have been meant as: each language's best
    /// in turn. Slow, up to a few tenths of a second.
    pub fn corrections(&self, word: &str) -> Vec<String> {
        let word = plain(word);
        let mut lists: Vec<_> = self
            .against(&word)
            .map(|dictionary| {
                let mut found = Vec::new();
                dictionary.words.suggest(&word, &mut found);
                found.into_iter()
            })
            .collect();
        let mut corrections: Vec<String> = Vec::new();
        loop {
            let mut any = false;
            for list in &mut lists {
                if let Some(found) = list.next() {
                    any = true;
                    if corrections.len() < CORRECTIONS && !corrections.contains(&found) {
                        corrections.push(found);
                    }
                }
            }
            if !any || corrections.len() == CORRECTIONS {
                return corrections;
            }
        }
    }

    /// The dictionaries of the script `word` is written in.
    fn against(&self, word: &str) -> impl Iterator<Item = &Arc<Dictionary>> {
        let script = word.chars().find_map(Script::of);
        self.dictionaries
            .iter()
            .filter(move |dictionary| Some(dictionary.script) == script)
    }

    fn knows(&self, word: &str) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = seen.get(word) {
            return *known;
        }
        let known = self.look_up(&plain(word));
        if seen.len() >= REMEMBERED {
            seen.clear();
        }
        seen.insert(word.to_owned(), known);
        known
    }

    fn look_up(&self, word: &str) -> bool {
        if self.own.contains(word) || self.own.contains(&word.to_lowercase()) {
            return true;
        }
        let mut against = self.against(word).peekable();
        against.peek().is_none() || against.any(|dictionary| dictionary.words.check(word))
    }
}

/// A word as the dictionaries spell it, with a straight apostrophe.
pub fn plain(word: &str) -> String {
    word.replace('’', "'")
}

/// Whether `letter` belongs in a word: letters, the marks on them, and what
/// joins or parts them in Persian and Hindi.
fn in_word(letter: char) -> bool {
    letter.is_alphanumeric()
        || matches!(letter, '_' | '\u{94d}' | '\u{200c}' | '\u{200d}')
        || ('\u{300}'..='\u{36f}').contains(&letter)
}

/// The words of a message to check: not in code, links, mentions, channels,
/// emoji, commands and file names, and none with a digit in it.
fn words(text: &str) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut from = 0;
    for code in code_in(text).into_iter().chain([text.len()..text.len()]) {
        for piece in pieces(&text[from..code.start]) {
            let start = from + piece.start;
            words_of(&text[start..from + piece.end], start, &mut words);
        }
        from = code.end;
    }
    words
}

/// The runs of `text` between spaces.
fn pieces(text: &str) -> Vec<Range<usize>> {
    let mut pieces = Vec::new();
    let mut start = None;
    for (at, letter) in text.char_indices() {
        match (letter.is_whitespace(), start) {
            (true, Some(from)) => {
                pieces.push(from..at);
                start = None;
            }
            (false, None) => start = Some(at),
            _ => {}
        }
    }
    pieces.extend(start.map(|from| from..text.len()));
    pieces
}

/// Where `text` has code, in single or triple backticks; one left open is
/// none, but for three, whose code goes on to the end as it's written.
fn code_in(text: &str) -> Vec<Range<usize>> {
    let mut code = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find('`').map(|at| from + at) {
        let ticks = text[start..]
            .bytes()
            .take_while(|byte| *byte == b'`')
            .count();
        let inside = start + ticks;
        let end = text[inside..].find(&text[start..inside]);
        match end {
            Some(end) => {
                from = inside + end + ticks;
                code.push(start..from);
            }
            None if ticks >= 3 => {
                code.push(start..text.len());
                break;
            }
            None => from = inside,
        }
    }
    code
}

fn words_of(piece: &str, start: usize, words: &mut Vec<Range<usize>>) {
    let bare = piece.trim_start_matches(|letter: char| "([{\"'*_~|>“‘«".contains(letter));
    // Mentions, channels, emoji and commands, and what an app wrote.
    if bare.starts_with(['@', '#', ':', '/', '<', '\\'])
        || piece.starts_with('<')
        || piece.contains("://")
        || piece.contains('@')
    {
        return;
    }
    let mut word = None;
    let mut letters = piece.char_indices().peekable();
    let mut found = Vec::new();
    while let Some((at, letter)) = letters.next() {
        let next = letters.peek().map(|(_, next)| *next);
        let inside = in_word(letter)
            // An apostrophe between letters.
            || word.is_some() && matches!(letter, '\'' | '’') && next.is_some_and(in_word);
        match (inside, word) {
            (true, None) => word = Some(at),
            (false, Some(from)) => {
                found.push(from..at);
                word = None;
                // `example.com` and `notes.txt` are names, not words.
                if letter == '.' && next.is_some_and(in_word) {
                    return;
                }
            }
            _ => {}
        }
    }
    found.extend(word.map(|from| from..piece.len()));
    for word in found {
        let word = trimmed(piece, word);
        let letters = &piece[word.clone()];
        if letters.chars().nth(1).is_some()
            && letters.chars().nth(LONGEST).is_none()
            && !letters.contains(|letter: char| letter.is_numeric() || letter == '_')
        {
            words.push(start + word.start..start + word.end);
        }
    }
}

/// `word` of `piece` without the underscores round it, which slant it.
fn trimmed(piece: &str, word: Range<usize>) -> Range<usize> {
    let letters = &piece[word.clone()];
    let start = word.start + letters.len() - letters.trim_start_matches('_').len();
    let end = word.end - (letters.len() - letters.trim_end_matches('_').len());
    start..end.max(start)
}

/// A small dictionary for tests, of the words given.
pub fn small(code: &'static str, words: &[&str]) -> Dictionary {
    let offered = offered(code).expect("an offered language");
    let list = format!("{}\n{}\n", words.len(), words.join("\n"));
    offered
        .parse(&[
            b"SET UTF-8\nTRY esianrtolcdugmphbyfvkwz\n".to_vec(),
            list.into_bytes(),
        ])
        .expect("a dictionary")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(text: &str) -> Vec<&str> {
        words(text).into_iter().map(|word| &text[word]).collect()
    }

    #[test]
    fn only_the_words_a_person_wrote_are_checked() {
        assert_eq!(
            checked("Hello, _nice_ **day** isn't it? (yes)"),
            ["Hello", "nice", "day", "isn't", "it", "yes"]
        );
        assert_eq!(
            checked("see https://exmaple.com/helo or www.exmaple.com, mail me@exmaple.com"),
            ["see", "or", "mail"]
        );
        assert_eq!(
            checked("@sombody in #genral :smlie: <@123> <:pog:1> /comand b4 snake_case a"),
            ["in"]
        );
        assert_eq!(
            checked("run `cargo tset` or ```\nlet x = fuo;\n``` then"),
            ["run", "or", "then"]
        );
        assert_eq!(checked("open ```fuo bar"), ["open"]);
        assert_eq!(checked("a lone ` tick"), ["lone", "tick"]);
        assert_eq!(checked("well-known l’homme"), ["well", "known", "l’homme"]);
        assert!(checked("").is_empty());
    }

    #[test]
    fn a_word_is_right_in_any_language_chosen_and_its_own_script() {
        let mut speller = Speller::default();
        assert!(speller.misspelt("helo", None).is_empty(), "no dictionary");
        speller.add(Arc::new(small("en_US", &["hello", "world"])));
        assert_eq!(speller.misspelt("helo world", None), [0..4]);
        assert_eq!(speller.misspelt("hallo world привт", None), [0..5]);
        speller.add(Arc::new(small("nl_NL", &["hallo", "wereld"])));
        assert!(speller.misspelt("Hallo world HELLO", None).is_empty());
        speller.add(Arc::new(small("ru_RU", &["привет"])));
        assert_eq!(speller.misspelt("привт", None), [0..10]);
        assert_eq!(speller.languages().count(), 3);
        speller.retain(|code| code != "ru_RU");
        assert!(speller.misspelt("привт", None).is_empty());
    }

    #[test]
    fn the_word_being_typed_waits_and_the_one_at_the_caret_is_found() {
        let mut speller = Speller::default();
        speller.add(Arc::new(small("en_US", &["hello", "world"])));
        assert!(speller.misspelt("hello wrld", Some(10)).is_empty());
        assert_eq!(speller.misspelt("hello wrld ", Some(11)), [6..10]);
        assert_eq!(speller.misspelt_at("hello wrld", 6), Some(6..10));
        assert_eq!(speller.misspelt_at("hello wrld", 10), Some(6..10));
        assert_eq!(speller.misspelt_at("hello wrld", 3), None);
        assert_eq!(speller.corrections("wrld"), ["world"]);
    }

    #[test]
    fn own_words_are_right_and_found_again() {
        let mut speller = Speller::default();
        speller.add(Arc::new(small("en_US", &["hello"])));
        assert_eq!(speller.misspelt("hello yapfast", None), [6..13]);
        speller.set_own(BTreeSet::from(["yapfast".to_owned()]));
        assert!(speller.misspelt("hello Yapfast yapfast", None).is_empty());
        assert_eq!(speller.own_in("yapfast hello yapfast", 20), Some(14..21));
        assert_eq!(speller.own_in("hello", 0), None);
        speller.set_own(BTreeSet::new());
        assert_eq!(speller.misspelt("hello yapfast", None), [6..13]);
    }

    #[test]
    fn a_dictionary_that_was_changed_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let language = offered("vi_VN").unwrap();
        let files = [b"SET UTF-8\n".to_vec(), b"1\nxin\n".to_vec()];
        assert!(language.keep(root.path(), &files).is_err());
        assert!(!root.path().join(FOLDER).exists());
    }

    #[test]
    fn dictionaries_in_older_encodings_are_read() {
        assert_eq!(decode(b"\xb1\xe6", "ISO8859-2").unwrap(), "ąć");
        assert_eq!(decode(b"\xe1\xf9\xfe", "ISO8859-7").unwrap(), "αωώ");
        assert_eq!(decode(b"\xa8\xe4", "ISO8859-15").unwrap(), "šä");
        assert_eq!(decode(b"stra\xdfe", "ISO8859-1").unwrap(), "straße");
        assert_eq!(decode("\u{feff}é".as_bytes(), "UTF-8").unwrap(), "é");
        assert!(decode(b"", "KOI8-R").is_err());
        for table in [LATIN_2, GREEK] {
            assert_eq!(table.chars().count(), 96);
        }
    }

    #[test]
    fn a_systems_language_finds_its_dictionary() {
        let code = |tag| spoken(tag).map(|language| language.code);
        assert_eq!(code("nl"), Some("nl_NL"));
        assert_eq!(code("nl_BE.UTF-8"), Some("nl_NL"));
        assert_eq!(code("en-AU"), Some("en_GB"));
        assert_eq!(code("en-CA"), Some("en_US"));
        assert_eq!(code("pt"), Some("pt_BR"));
        assert_eq!(code("pt-PT"), Some("pt_PT"));
        assert_eq!(code("no"), Some("nb_NO"));
        assert_eq!(code("ja"), None);
    }

    /// Reads every dictionary offered from the folder in
    /// `YAPFAST_DICTIONARIES`, for a change to [`OFFERED`].
    #[test]
    #[ignore = "needs the dictionaries"]
    fn every_dictionary_offered_can_be_read() {
        let folder = PathBuf::from(std::env::var("YAPFAST_DICTIONARIES").unwrap());
        for language in OFFERED {
            let files = ["aff", "dic"].map(|ending| {
                let name = language.path.rsplit('/').next().unwrap();
                std::fs::read(folder.join(format!("{name}.{ending}"))).unwrap()
            });
            assert!(language.genuine(&files), "{}", language.code);
            language.parse(&files).unwrap();
        }
    }
}
