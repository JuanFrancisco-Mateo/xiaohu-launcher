//! The places of the game's scripts that [`super`] corrects.
//!
//! Which places they are, their numbers and their sums are from **EngineHook** 3.3 (`sites/script-time-rows.toml`, GPL-3.0-or-later), 38 of the 42 it
//! has on by itself. For each the instruction there was worked out from its bytes and is the number named here. What a script is called, or does with
//! the number, is not known here: the scripts lie packed and locked in the game's files, and only the game opens them. (A script's number is a sum over
//! its name. Of likely words these fit, which is no proof: 0x17ca1d94 `gamemodes`, 0x73e0c081 `bankheistfinale`, 0x974213cc `airportheistfinale`,
//! 0xe991e78d `introairboat`, 0xd8ead8ed `fightchallenge`.)
//!
//! A word has the first half of the script's number and what is done there: `wait` counts updates up to a limit, `step` adds a little with each, `ease`
//! goes a share of the way with each, `fade` takes a share off with each.
//!
//! Left out of the 42:
//!
//! - three that wait until a count of updates is *equal* to a number (0x704bf457 at 0xa092, 0x238addf2 at 0x8ba2, 0xae520239 at 0x15520). When the
//!   frame rate falls while one waits, the number comes down past the count, and what waits for it may never go on;
//! - one that makes a number a tenth larger three times over in the prompts of a fight (0xd8ead8ed at 0x9606). Whether that is with each update or with
//!   each prompt is not known. A twentieth with each update (`d8ea-step`) fills a bar in 20; made a tenth more each time as well it would be full after 11,
//!   a third of a second, which is hardly meant. With each prompt the correction would be wrong.

use super::clock::Rule::{self, Count, Power, Share, Step};

/// What is changed in one function of one script.
pub(super) struct Row {
    /// Turns it off.
    pub(super) word: &'static str,
    /// The script's number.
    pub(super) script: u32,
    pub(super) code_len: usize,
    /// Where the function begins in the script's code, and how long it is.
    pub(super) function: (usize, usize),
    /// BLAKE3 of the whole function.
    pub(super) digest: &'static str,
    /// Where an instruction puts a number on the stack, what the script does with it, and the number.
    pub(super) edits: &'static [(usize, Rule, f32)],
}

pub(super) const ROWS: &[Row] = &[
    Row {
        word: "cf48-wait",
        script: 0xcf4876ea,
        code_len: 449215,
        function: (0x3c51d, 1934),
        digest: "bab68eb0c22a6942ea1b949ede7892dcd9dc862675ed827ced992fccc0f8df8c",
        edits: &[(0x3cb32, Count, 10.0)],
    },
    Row {
        word: "ab00-wait",
        script: 0xab0000a4,
        code_len: 48617,
        function: (0x8d3f, 6716),
        digest: "69421e51eb9d199f8d1d1ce8a6a563b808e6493d6006a81d0ae584d1fa43b2fb",
        edits: &[(0x92ec, Count, 100.0), (0x9300, Count, 100.0)],
    },
    Row {
        word: "4dfb-wait",
        script: 0x4dfbab10,
        code_len: 30918,
        function: (0x2167, 1608),
        digest: "d728fc6f4b29a4e82427efc27e1d8e9cbdbe334bbebd42334981b3334fbfea84",
        edits: &[(0x2731, Count, 50.0)],
    },
    Row {
        word: "c7f6-wait",
        script: 0xc7f64ce1,
        code_len: 90460,
        function: (0x10a87, 4246),
        digest: "264f700a195761edd13c15ba11374a78a0e716f8f223e1b3d31871a987031d4b",
        edits: &[(0x11314, Count, 500.0)],
    },
    Row {
        word: "17ca-wait-a",
        script: 0x17ca1d94,
        code_len: 3071533,
        function: (0x1b3092, 331),
        digest: "174c7c637a4502384da0d1168a3e3b7ad1a8192ee1e8b7a8287f460ad4e5d027",
        edits: &[(0x1b3113, Count, 180.0)],
    },
    Row {
        word: "17ca-wait-b",
        script: 0x17ca1d94,
        code_len: 3071533,
        function: (0x25043a, 696),
        digest: "a60883e8a513f1929add0e4eb8e6e418c6c9f22b4891d39ca3867ceb98fe75e6",
        edits: &[(0x2504bb, Count, 180.0)],
    },
    Row {
        word: "ee31-wait",
        script: 0xee3186af,
        code_len: 490414,
        function: (0x20595, 750),
        digest: "178df3e7c36a758c107de7a0dd1652ecb5a6d1bec79d953555dfbbec6b8a38eb",
        edits: &[(0x20804, Count, 50.0)],
    },
    Row {
        word: "6c65-wait",
        script: 0x6c653e50,
        code_len: 803698,
        function: (0x9e0bb, 150),
        digest: "1cbeb1dd0c14d0b64359561e1f76db75528a2d76c1c3f7acb059d734b2e2bf08",
        edits: &[(0x9e0e1, Count, 10.0), (0x9e0f7, Count, 10.0)],
    },
    Row {
        word: "359b-wait-a",
        script: 0x359b4f78,
        code_len: 406401,
        function: (0x4302a, 297),
        digest: "15f1c087ab8554b9245ae5c04a05c1d0fc7b45fe6f9f11f32156b8d46b48ebd3",
        edits: &[(0x4310e, Count, 15.0)],
    },
    Row {
        word: "359b-wait-b",
        script: 0x359b4f78,
        code_len: 406401,
        function: (0x61ab7, 2314),
        digest: "e8e98c25de70cbe6cc1623fc1b8740c737310e3f661708970c3fd98f5371c68d",
        edits: &[(0x61f34, Count, 21.0), (0x61f91, Count, 30.0)],
    },
    Row {
        word: "9742-step",
        script: 0x974213cc,
        code_len: 669879,
        function: (0x1e4, 1440),
        digest: "f7c8b4ab456f1591ec8fc22804eb47610ead73e178c840cd7b2afdd877014bc8",
        edits: &[(0x3e5, Step, 0.001), (0x491, Step, 0.002), (0x53d, Step, 0.0025), (0x5e9, Step, 0.003), (0x695, Step, 0.0035), (0x73e, Step, 0.004)],
    },
    Row {
        word: "0fd9-step-a",
        script: 0x0fd9b621,
        code_len: 36207,
        function: (0x57a0, 815),
        digest: "8e1fec9ec92d42fbd941bfca1d8dc108682dc95cad9b666a3d60d48fd6e70053",
        edits: &[(0x5859, Step, 0.03)],
    },
    Row {
        word: "0fd9-step-b",
        script: 0x0fd9b621,
        code_len: 36207,
        function: (0x5acf, 751),
        digest: "63d406316f4824b1c59f48c247134ee3e7d863300b4a08e70478411ad8a4c43d",
        edits: &[(0x5b88, Step, 0.03)],
    },
    Row {
        word: "d8ea-step",
        script: 0xd8ead8ed,
        code_len: 122538,
        function: (0xf4a1, 261),
        digest: "4211ba85a3ea5cb958b48781799c9f9707f182d2d21b02e14a7c200cce7ba6fc",
        edits: &[(0xf519, Step, 0.05)],
    },
    Row {
        word: "fedf-step",
        script: 0xfedf9406,
        code_len: 231593,
        function: (0x38e8, 1820),
        digest: "e7c2f9a7b6cdd4e64f7bedfb05eb3783ebaca4b015c3273daf3fdddd868a5886",
        edits: &[(0x3b2e, Share, 0.1), (0x3bd1, Step, 0.3), (0x3c38, Step, 0.3), (0x3ed8, Step, 0.3), (0x3f3c, Step, 0.3), (0x3f62, Step, 0.03), (0x3f88, Step, 0.025), (0x3fe6, Share, 0.1)],
    },
    Row {
        word: "cf48-fade",
        script: 0xcf4876ea,
        code_len: 449215,
        function: (0x2b77e, 702),
        digest: "09ed53f526e03f6e8dd7903aaec249088a54f81dda70e983f49467c0cadd24f7",
        edits: &[(0x2b936, Power, 0.8)],
    },
    Row {
        word: "73e0-ease-a",
        script: 0x73e0c081,
        code_len: 2206759,
        function: (0x6fedb, 3255),
        digest: "94f0860fb50bab24b320df533197ace2abd539553b60030672afa37e1c5f4c57",
        edits: &[(0x709a8, Share, 0.125)],
    },
    Row {
        word: "73e0-ease-b",
        script: 0x73e0c081,
        code_len: 2206759,
        function: (0x64ce9, 644),
        digest: "40fb893fcfa342ea32192a5fcb99d5263d659f29014497eef32b353625976717",
        edits: &[(0x64f4d, Share, 0.025)],
    },
    Row {
        word: "73e0-ease-c",
        script: 0x73e0c081,
        code_len: 2206759,
        function: (0x64f6d, 389),
        digest: "4a028e4c57fb6a89f16a4cdfcceda2df25c363892527e56942a41918554a29ad",
        edits: &[(0x650d2, Share, 0.025)],
    },
    Row {
        word: "7937-ease-a",
        script: 0x7937ee84,
        code_len: 809342,
        function: (0x2f327, 371),
        digest: "bdbf8121c7399371e2a4e4b10ace3757ade6f7db90b829da0914fba776655082",
        edits: &[(0x2f473, Share, 0.025)],
    },
    Row {
        word: "7937-ease-b",
        script: 0x7937ee84,
        code_len: 809342,
        function: (0x30053, 766),
        digest: "65ca42fec90e5554d5777bf9240738759090a83c3cbc61df4bc0ab7602742a6b",
        edits: &[(0x3032a, Share, 0.025)],
    },
    Row {
        word: "7937-ease-c",
        script: 0x7937ee84,
        code_len: 809342,
        function: (0x30351, 393),
        digest: "502ed77bfc67169ba0019b8a3129a9a4064af9dde357c09b627f70389f43333a",
        edits: &[(0x304ba, Share, 0.025)],
    },
    Row {
        word: "e991-ease-a",
        script: 0xe991e78d,
        code_len: 444732,
        function: (0x1fccd, 1080),
        digest: "eb9bff8bd7e6cf0b62386e13720631c692220a1ebb9d8d63de357bd40ada7310",
        edits: &[(0x1fe51, Share, 0.025)],
    },
    Row {
        word: "e991-ease-b",
        script: 0xe991e78d,
        code_len: 444732,
        function: (0x44061, 1497),
        digest: "347f1bc1fb030fdfd6aff98fe996637dced732eae35ff9ba133e886c4bb5cfb6",
        edits: &[(0x44386, Share, 0.025)],
    },
    Row {
        word: "e991-ease-c",
        script: 0xe991e78d,
        code_len: 444732,
        function: (0x500c2, 357),
        digest: "851e09ea62e3099cb625c84f31094c9f12314eae3a2bd78126dd0cc3388491a7",
        edits: &[(0x50207, Share, 0.025)],
    },
    Row {
        word: "e991-ease-d",
        script: 0xe991e78d,
        code_len: 444732,
        function: (0x50227, 386),
        digest: "5c1ac70b183017c65b226c2c88279e860cdcc0ecafa66cc6eb010c8c0e9c0180",
        edits: &[(0x50389, Share, 0.025)],
    },
    Row {
        word: "b4a1-ease-a",
        script: 0xb4a14a2f,
        code_len: 339698,
        function: (0x8456, 1051),
        digest: "fd6a0aceb526c5320f93eb36550c8607b999d4314b356a6dccf8229cd4b1650a",
        edits: &[(0x8678, Share, 0.125), (0x8730, Share, 0.0125), (0x874a, Share, 0.0325)],
    },
    Row {
        word: "b4a1-ease-b",
        script: 0xb4a14a2f,
        code_len: 339698,
        function: (0xc680, 1066),
        digest: "a829d01ca1e5b6e4d2643f8e7041273eff8455a6b80fb5d5f17e1cf40e144789",
        edits: &[(0xca7a, Share, 0.025)],
    },
    Row {
        word: "b4a1-ease-c",
        script: 0xb4a14a2f,
        code_len: 339698,
        function: (0x33fda, 502),
        digest: "9dbe45cb33a786432e81f007dfc5b9e3d8e0c7b418e4030a28ae30871e0f37b1",
        edits: &[(0x341a9, Share, 0.025)],
    },
    Row {
        word: "fedf-ease",
        script: 0xfedf9406,
        code_len: 231593,
        function: (0x2e7e4, 4585),
        digest: "25bf6cee74457253279f7ef4e624895fec569611bbc73b9b8c9d516f14f0188f",
        edits: &[(0x2eeb2, Share, 0.1), (0x2eecb, Share, 0.025)],
    },
    Row {
        word: "d8fd-ease-a",
        script: 0xd8fde5e2,
        code_len: 390094,
        function: (0x18edf, 2117),
        digest: "78108f1f75c08dfd64aa44124534dc87e5d33731dbcd7c5466cdcb4a5e048e70",
        edits: &[(0x1965f, Share, 0.05)],
    },
    Row {
        word: "d8fd-ease-b",
        script: 0xd8fde5e2,
        code_len: 390094,
        function: (0x31041, 1392),
        digest: "f4213e075795d68c526fa53b6a292934f9c82aca05bf33c6b1ae2a11d856c2fc",
        edits: &[(0x31417, Share, 0.05), (0x314b1, Share, 0.05), (0x3152b, Share, 0.05)],
    },
    Row {
        word: "d8fd-ease-c",
        script: 0xd8fde5e2,
        code_len: 390094,
        function: (0x4d5d7, 1405),
        digest: "139f9cd4fa81869537d8e1df8f9ee668ac0819b5f1382884941a91700e7ad338",
        edits: &[(0x4daa3, Share, 0.15)],
    },
    Row {
        word: "d5ef-ease-a",
        script: 0xd5eff4b9,
        code_len: 41548,
        function: (0x3d08, 346),
        digest: "37d8e05c5cf0f0bfe7dc4f9d223f2f2f890cffe82cafcdf2258bc4ec216c454b",
        edits: &[(0x3e49, Share, 0.1)],
    },
    Row {
        word: "d5ef-ease-b",
        script: 0xd5eff4b9,
        code_len: 41548,
        function: (0x3e62, 260),
        digest: "d6973508a9065bfe11e00d7d9af040af0be89a99b9cfec65eac91ebd739cb96a",
        edits: &[(0x3f50, Share, 0.1)],
    },
    Row {
        word: "2327-ease",
        script: 0x232799fc,
        code_len: 105385,
        function: (0x5aa, 183),
        digest: "f6792b0ed3102d511f536b96f80d1af9c222ba4b95aac88fec656638f696c47e",
        edits: &[(0x5d6, Share, 0.2), (0x60a, Share, 0.2)],
    },
    Row {
        word: "0b49-ease",
        script: 0x0b496285,
        code_len: 269558,
        function: (0x33382, 4980),
        digest: "4f13b19979b17ed36a81ee54bc98e54df01a3e729b65d44b277efa5ecd055407",
        edits: &[(0x33d6a, Share, 0.25), (0x33d80, Share, 0.25)],
    },
    Row {
        word: "22b0-ease",
        script: 0x22b017c9,
        code_len: 221046,
        function: (0x1fabe, 2796),
        digest: "e1b86d8a1c75887babb678f1fa39bc1294123275b62d44e37f51b84afd5ef6d5",
        edits: &[(0x2037f, Share, 0.05)],
    },
];
