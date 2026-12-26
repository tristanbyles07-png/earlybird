//! The views: what is in the sky, and the land in front of it. Every server has one of them.

use std::sync::LazyLock;

use earlybird_core::{ServerId, ServerState};

/// The land is drawn on a sheet of this size, and grows with the window from there.
pub const WIDE: f32 = 1280.;
pub const HIGH: f32 = 240.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Hills,
    Peaks,
    Roofs,
    Pines,
    City,
    Sea,
    Desert,
    Blossoms,
    Lagoon,
    Snow,
    Balloons,
    Moon,
}

/// A sky from top to bottom, and the land below it: far off, and near.
pub struct Scene {
    pub sky: [u32; 3],
    pub far: u32,
    pub near: u32,
}

pub struct Colours {
    /// The view itself, as on the home screen.
    pub open: Scene,
    pub sun: u32,
    /// What catches the light between far and near.
    pub lit: u32,
    /// The same view, quieter, behind a conversation.
    pub night: Scene,
    pub day: Scene,
}

const fn scene(sky: [u32; 3], far: u32, near: u32) -> Scene {
    Scene { sky, far, near }
}

const HILLS: Colours = Colours {
    open: scene([0x1F346C, 0x7D6DAE, 0xFFAA7A], 0x7A5283, 0x241B45),
    sun: 0xFFE9B8,
    lit: 0x4C3568,
    night: scene([0x16265A, 0x4A4288, 0x93463F], 0x6E3650, 0x2A1A3C),
    day: scene([0xB9CBF7, 0xE9CFE3, 0xFFD9B4], 0xF4C6B2, 0xE9B3A9),
};
const PEAKS: Colours = Colours {
    open: scene([0x0A4A82, 0x3A9FD8, 0xD2F1FF], 0x5C9DC2, 0x0B3450),
    sun: 0xFFFFFF,
    lit: 0xF4FBFF,
    night: scene([0x08355F, 0x0E5C8C, 0x176C80], 0x0D4F6C, 0x062A40),
    day: scene([0x9FD8F7, 0xCDEBFA, 0xEFFAF3], 0xC2E3F0, 0xA8D2E4),
};
const ROOFS: Colours = Colours {
    open: scene([0x35184E, 0xB63E62, 0xFFB456], 0x8A3757, 0x2A1233),
    sun: 0xFFE2A6,
    lit: 0xFFFFFF,
    night: scene([0x2C1545, 0x742850, 0x9A4A1E], 0x5F2140, 0x26102C),
    day: scene([0xD9BDF2, 0xFFC4C4, 0xFFDDA8], 0xF9BCA8, 0xEDA898),
};
const PINES: Colours = Colours {
    open: scene([0x051C31, 0x0E6C6A, 0x8CEBB2], 0x167070, 0x05222B),
    sun: 0xEFFFE6,
    lit: 0xFFFFFF,
    night: scene([0x051A2D, 0x0B4C53, 0x1B6A57], 0x0C454A, 0x04202A),
    day: scene([0xA9E3D3, 0xCDEFE3, 0xEEF7D6], 0xBBE3C8, 0x9DD1B5),
};
const CITY: Colours = Colours {
    open: scene([0x060A20, 0x1E2B70, 0x7466DE], 0x2A3482, 0x090D27),
    sun: 0xF4F1FF,
    lit: 0xFFFFFF,
    night: scene([0x070B22, 0x1C2862, 0x453C94], 0x222B6B, 0x090C24),
    day: scene([0xBFC8F2, 0xD9DAFA, 0xEFE4FF], 0xCDCCF2, 0xB8B9E8),
};
const SEA: Colours = Colours {
    open: scene([0x22303C, 0x5C7A8D, 0xDCE7E2], 0x4D6E82, 0x172833),
    sun: 0xFBF7E8,
    lit: 0x8FAEBC,
    night: scene([0x1B2631, 0x334D5C, 0x4A636D], 0x2C4656, 0x14222C),
    day: scene([0xBCCBD6, 0xDCE6EA, 0xF4EBDD], 0xC9D8DF, 0xB1C5CF),
};
const DESERT: Colours = Colours {
    open: scene([0x0F5468, 0x63B0A6, 0xFFDFA0], 0xC4623F, 0x4A1B2B),
    sun: 0xFFF3CF,
    lit: 0xE58A55,
    night: scene([0x0D3644, 0x5A3D42, 0x8A4A2E], 0x6E3228, 0x2C121C),
    day: scene([0xB9E0E4, 0xF5DECB, 0xFFE2B6], 0xF3C5A2, 0xE8B093),
};
const BLOSSOMS: Colours = Colours {
    open: scene([0x47408F, 0xD48DC4, 0xFFE3DE], 0xA389C9, 0x35193F),
    sun: 0xFFFAF0,
    lit: 0xFFB3CE,
    night: scene([0x272150, 0x5C3563, 0x7F4459], 0x573058, 0x261534),
    day: scene([0xD8D0F6, 0xF9DAEB, 0xFFEBE2], 0xF4C9DF, 0xEAB4CF),
};
const LAGOON: Colours = Colours {
    open: scene([0x06587F, 0x2DB3B7, 0xFFF0B4], 0x1C93A6, 0x07343E),
    sun: 0xFFF9DA,
    lit: 0xB9F2E3,
    night: scene([0x063853, 0x0B5F6B, 0x1B6F5F], 0x0A4B5B, 0x042730),
    day: scene([0xA8DDF1, 0xCDF0EA, 0xFFF5D4], 0xBCE6E5, 0xA0D7D3),
};
const SNOW: Colours = Colours {
    open: scene([0x2A3A7A, 0x98A3E0, 0xFBD9E6], 0xB4BFEC, 0x232E5C),
    sun: 0xFFF4E4,
    lit: 0xF3F6FF,
    night: scene([0x1B2553, 0x3C4685, 0x584A7A], 0x343F78, 0x141B40),
    day: scene([0xC8D4F8, 0xE4E5FB, 0xFDEAF0], 0xD6DEF7, 0xBCC8EC),
};
const BALLOONS: Colours = Colours {
    open: scene([0x33507E, 0xC79A8A, 0xFFE3A4], 0xC65F2C, 0x3A1814),
    sun: 0xFFF6D6,
    lit: 0xF3AC3F,
    night: scene([0x1F3150, 0x5A4040, 0x85501F], 0x6B3520, 0x281312),
    day: scene([0xC6D6EE, 0xF1DFD2, 0xFFE8B8], 0xF6CB9E, 0xEAB287),
};
const MOON: Colours = Colours {
    open: scene([0x030309, 0x101024, 0x35345A], 0x77738F, 0x24222F),
    sun: 0x62B4FF,
    lit: 0xA7A3BC,
    night: scene([0x2C2E4B, 0x36375F, 0x4B4975], 0x55516F, 0x211F33),
    day: scene([0xD5D5E6, 0xE5E3F1, 0xF4F1F8], 0xD0CDE0, 0xBBB7CF),
};

impl View {
    /// In the order they are numbered in what copies tell each other: a new one goes last.
    pub const ALL: [Self; 12] = [
        Self::Hills,
        Self::Peaks,
        Self::Roofs,
        Self::Pines,
        Self::City,
        Self::Sea,
        Self::Desert,
        Self::Blossoms,
        Self::Lagoon,
        Self::Snow,
        Self::Balloons,
        Self::Moon,
    ];
    /// Those a server may have without anyone choosing. The city is what our own places have. It stays at these, or
    /// servers would change, and look different to those with an older version.
    const GIVEN: [Self; 5] = [Self::Hills, Self::Peaks, Self::Roofs, Self::Pines, Self::Sea];

    pub fn name(self) -> &'static str {
        match self {
            Self::Hills => "Hills at dawn",
            Self::Peaks => "Peaks at noon",
            Self::Roofs => "Rooftops at dusk",
            Self::Pines => "Pines and northern lights",
            Self::City => "City at midnight",
            Self::Sea => "Sea after rain",
            Self::Desert => "Desert before evening",
            Self::Blossoms => "Blossoms in spring",
            Self::Lagoon => "Palms by the lagoon",
            Self::Snow => "Cabins in the snow",
            Self::Balloons => "Balloons in autumn",
            Self::Moon => "Earth from the moon",
        }
    }

    pub fn number(self) -> u8 {
        self as u8
    }

    /// The one chosen for a server. One that this version does not know counts as not chosen.
    pub fn of(server: &ServerState) -> Self {
        let chosen = server.view.and_then(|number| Self::ALL.get(usize::from(number)));
        chosen.copied().unwrap_or_else(|| Self::given(&server.id))
    }

    /// Whether what is lit belongs behind a conversation as well, in the colour of the land: trees without their
    /// blossoms would look dead, and an autumn sky without balloons empty.
    pub fn lit_behind(self) -> bool {
        matches!(self, Self::Blossoms | Self::Balloons)
    }

    /// The one a server has for as long as none is chosen: the same for everybody.
    pub fn given(server: &ServerId) -> Self {
        // Not the first byte, which its colour in the simple design comes from.
        Self::GIVEN[usize::from(server[1]) % Self::GIVEN.len()]
    }

    pub fn colours(self) -> &'static Colours {
        match self {
            Self::Hills => &HILLS,
            Self::Peaks => &PEAKS,
            Self::Roofs => &ROOFS,
            Self::Pines => &PINES,
            Self::City => &CITY,
            Self::Sea => &SEA,
            Self::Desert => &DESERT,
            Self::Blossoms => &BLOSSOMS,
            Self::Lagoon => &LAGOON,
            Self::Snow => &SNOW,
            Self::Balloons => &BALLOONS,
            Self::Moon => &MOON,
        }
    }

    pub fn behind(self, night: bool) -> &'static Scene {
        let colours = self.colours();
        if night { &colours.night } else { &colours.day }
    }

    pub fn land(self) -> &'static Land {
        &LANDS[self as usize]
    }
}

/// One stroke of an outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stroke {
    Move(f32, f32),
    Line(f32, f32),
    Curve([f32; 6]),
    Close,
}

/// What stands in a view, on a sheet of `WIDE` by `HIGH`.
pub struct Land {
    pub far: Vec<Stroke>,
    pub lit: Vec<Stroke>,
    pub near: Vec<Stroke>,
    /// Lamps behind windows.
    pub lamps: Vec<Stroke>,
}

static LANDS: LazyLock<[Land; 12]> = LazyLock::new(|| {
    let land = |far: &str, lit: &str, near: &str, lamps: &str| Land {
        far: outline(far),
        lit: outline(lit),
        near: outline(near),
        lamps: outline(lamps),
    };
    let pines = [
        format!("M0 170H1280V240H0Z{}", firs(46., 58., 176., &[76., 98., 62., 110., 84., 70., 102.], -20.)),
        format!("M0 214H1280V240H0Z{}", firs(86., 104., 220., &[112., 150., 96., 168., 124., 104.], -40.)),
    ];
    let (wide, tall) = ([70., 56., 84., 62., 48., 76.], [92., 138., 70., 118., 156., 84., 104.]);
    let city = [
        towers(&[54., 72., 48., 66.], &[120., 164., 98., 190., 142., 110.], -12.),
        towers(&wide, &tall, -20.),
        windows(&wide, &tall, -20.),
    ];
    [
        land(
            "M0 120C120 70 240 60 360 100C470 136 560 150 660 112C780 66 880 60 1000 96C1110 128 1200 110 1280 84V240H0Z",
            "M0 158C180 196 330 132 520 146S860 198 1040 152S1230 132 1280 138V240H0Z",
            "M0 176C140 140 260 150 400 178C520 202 600 196 700 164C820 126 960 140 1080 172C1160 192 1230 186 1280 174V240H0Z",
            "",
        ),
        land(
            "M0 150L110 84L190 132L300 52L410 128L520 40L600 96L690 8L800 92L880 60L990 138L1100 74L1200 128L1280 92V240H0Z",
            "M690 8L727 36L708 48L694 36L676 52L659 39ZM520 40L550 61L532 70L520 60L506 74L492 60ZM300 52L333 75L314 84L301 74L286 86L271 73ZM1100 74L1128 90L1110 98L1100 90L1086 100L1074 90Z",
            "M0 206L130 150L230 188L360 128L470 178L590 112L700 170L820 120L930 184L1060 140L1180 194L1280 160V240H0Z",
            "",
        ),
        land(
            "M0 240V150L60 112L120 150V136H200V120L250 84L300 120V148H380V110L440 70L500 110V140H560V100L600 74L640 100V128L700 88L760 128V146H840V104L900 66L960 104V138H1040V118H1120V142L1180 104L1240 142H1280V240Z",
            "",
            "M0 240V196L80 148L160 196H200V176H290L350 134L410 176V200H470V170L500 151V128H520V139L560 114L650 170V204H700V160H730V140H752V160H800L868 116L936 160V198H1000V180H1090L1150 140L1210 180H1280V240Z",
            "M70 182h14v18h-14ZM538 158h12v16h-12ZM560 158h12v16h-12ZM538 196h12v16h-12ZM860 152h14v18h-14ZM342 170h14v18h-14ZM1142 174h14v18h-14ZM722 176h11v15h-11ZM764 176h11v15h-11ZM764 204h11v15h-11ZM604 196h12v16h-12Z",
        ),
        land(&pines[0], "", &pines[1], ""),
        land(&city[0], "", &city[1], &city[2]),
        land(
            "M0 112H1280V240H0Z",
            "M560 164h84v4h-84ZM600 176h56v4h-56ZM770 158h70v4h-70ZM800 174h96v4h-96ZM460 180h60v4h-60ZM940 164h60v4h-60Z",
            "M0 212C200 190 420 216 640 206S1080 190 1280 208V240H0ZM676 128H744L728 150H692ZM708 122V56L752 122ZM702 122V72L672 122Z",
            "",
        ),
        land(
            "M0 156H70L92 98H214L236 156H352L366 122H424L438 60H566L582 122H640L658 156H806L818 112H852L862 82H940L950 112H986L1000 156H1130L1144 116H1240L1254 156H1280V240H0Z",
            "M540 60H566L582 122H640L658 156H600L586 130H556ZM922 82H940L950 112H986L1000 156H962L950 122H930ZM196 98H214L236 156H208ZM1222 116H1240L1254 156H1232ZM452 84H520V89H452ZM470 100H536V105H470ZM872 96H908V100H872ZM112 116H170V121H112Z",
            &format!(
                "M0 196C130 158 262 168 380 190S600 214 720 184S980 160 1090 184S1230 198 1280 188V240H0Z{}{}{}{}",
                cactus(330., 190., 88.),
                cactus(742., 186., 60.),
                cactus(1030., 178., 78.),
                cactus(132., 176., 54.),
            ),
            "",
        ),
        land(
            "M0 176C170 168 330 128 470 52L486 44L498 50L512 44L526 52C668 128 820 172 1280 176V240H0Z",
            &format!(
                "M470 52L486 44L498 50L512 44L526 52C546 64 560 72 574 80L552 90L536 78L520 94L500 78L482 94L464 78L446 88L424 80C440 72 454 62 470 52Z{}{}{}{}{}",
                blossom(236., 122., 1.),
                blossom(356., 152., 0.62),
                blossom(934., 112., 1.12),
                blossom(1080., 146., 0.7),
                blossom(84., 146., 0.72),
            ),
            &format!(
                "M0 200C200 180 420 206 640 196S1060 182 1280 200V240H0Z{}{}{}{}{}{TORII}",
                trunk(236., 122., 1.),
                trunk(356., 152., 0.62),
                trunk(934., 112., 1.12),
                trunk(1080., 146., 0.7),
                trunk(84., 146., 0.72),
            ),
            "",
        ),
        land(
            "M0 132H150C210 100 262 92 316 112C350 122 372 128 396 132H880C930 104 984 98 1040 112C1080 122 1110 128 1136 132H1280V240H0Z",
            "M520 150h110v4h-110ZM566 164h170v4h-170ZM660 142h70v4h-70ZM440 176h84v4h-84ZM780 156h90v4h-90ZM760 180h120v4h-120ZM620 192h70v4h-70Z",
            &format!(
                "M0 206C120 180 300 178 420 198C520 212 660 216 780 212C900 206 1010 184 1280 186V240H0Z{}{}{}{}",
                palm(300., 192., 126., 40.),
                palm(236., 190., 88., -34.),
                palm(1010., 194., 110., -44.),
                palm(1110., 190., 146., 30.),
            ),
            "",
        ),
        land(
            "M0 128C110 84 220 78 340 112C450 142 540 134 640 100C770 58 880 62 1000 98C1110 130 1200 122 1280 102V240H0Z",
            "M0 158C170 128 330 134 500 158S860 176 1020 152S1210 142 1280 150V240H0Z",
            &format!("M0 206C180 192 420 210 640 204S1080 192 1280 206V240H0Z{}{}", CABINS, snowy_firs()),
            "M446 184h14v14h-14ZM474 184h14v14h-14ZM832 186h13v13h-13ZM858 186h13v13h-13ZM612 192h10v11h-10Z",
        ),
        land(
            &format!("M0 178H1280V240H0Z{}", woods(74., 168., &[46., 34., 54., 40., 50., 32.], 14.)),
            &format!(
                "M0 204H1280V240H0Z{}{}{}{}",
                woods(104., 202., &[38., 50., 32., 46.], 6.),
                balloon(452., 46., 34.),
                balloon(596., 86., 19.),
                balloon(948., 52., 25.),
            ),
            &format!("M0 216H1280V240H0Z{}", woods(88., 216., &[34., 24., 40., 28., 32.], 0.)),
            "",
        ),
        land(
            "M0 150C120 128 250 122 390 134C520 146 640 150 770 134C910 116 1080 118 1280 146V240H0Z",
            &format!(
                "{}{}{}{}{}",
                ball(330., 156., 46., 9.),
                ball(560., 172., 30., 6.),
                ball(872., 150., 60., 11.),
                ball(1060., 168., 28., 6.),
                ball(150., 168., 34., 7.),
            ),
            &format!("M0 204C170 176 330 190 480 200S760 212 900 196S1160 178 1280 194V240H0Z{ROCKET}{DOMES}"),
            "M396 24h4v4h-4ZM468 66h3v3h-3ZM540 12h4v4h-4ZM612 48h3v3h-3ZM676 90h4v4h-4ZM724 22h3v3h-3ZM980 74h3v3h-3ZM300 82h3v3h-3ZM214 36h4v4h-4ZM1076 40h4v4h-4ZM1172 78h3v3h-3ZM98 70h3v3h-3ZM1238 28h4v4h-4ZM438 138h10v10h-10ZM600 186h10v8h-10ZM620 186h10v8h-10ZM672 190h8v7h-8Z",
        ),
    ]
});

/// A gate as they stand before a shrine.
const TORII: &str = "M600 92C640 102 700 102 740 92L736 108C700 114 640 114 604 108ZM614 122H726V132H614ZM628 108H641L637 204H622ZM699 108H712L718 204H703ZM663 110H677V124H663Z";
const CABINS: &str = "M430 212V172L467 138L504 172V212ZM420 178L467 132L514 178L508 184L467 144L426 184ZM484 134H496V160L484 150ZM818 212V178L852 146L886 178V212ZM808 184L852 140L896 184L890 190L852 152L814 190ZM600 212V188L617 172L634 188V212Z";
/// It has just landed.
const ROCKET: &str = "M428 176V130C428 108 434 94 443 84C452 94 458 108 458 130V176ZM428 148L414 172V198L430 178ZM458 148L472 172V198L456 178ZM420 198H466V204H420Z";
const DOMES: &str = "M574 216V206C574 172 640 172 640 206V216ZM654 216V208C654 184 700 184 700 208V216ZM636 196H660V216H636ZM604 158H608V182H604Z";

/// Something round, as wide and as high as that to each side of its middle.
fn ball(x: f32, y: f32, wide: f32, high: f32) -> String {
    let (a, b) = (wide * 0.5523, high * 0.5523);
    let (left, right, top, bottom) = (x - wide, x + wide, y - high, y + high);
    // All shapes go round the same way. Where two that do not lie over each other, there would be a hole.
    format!(
        "M{left} {y}C{left} {} {} {top} {x} {top}C{} {top} {right} {} {right} {y}C{right} {} {} {bottom} {x} {bottom}C{} {bottom} {left} {} {left} {y}Z",
        y - b,
        x - a,
        x + a,
        y - b,
        y + b,
        x + a,
        x - a,
        y + b,
    )
}

/// A cactus with two arms.
fn cactus(x: f32, ground: f32, tall: f32) -> String {
    let unit = tall / 80.;
    let part = |left: f32, top: f32, wide: f32, high: f32| {
        // Round at its top.
        let (left, right) = (x + left * unit, x + (left + wide) * unit);
        let (top, bottom) = (ground - top * unit, ground - (top - high) * unit + 6.);
        let (soft, over) = (top + wide * unit * 0.5, top - wide * unit * 0.16);
        format!("M{left} {bottom}V{soft}C{left} {over} {right} {over} {right} {soft}V{bottom}Z")
    };
    let arm = |from: f32, to: f32, at: f32| {
        let [from, to] = [x + from * unit, x + to * unit];
        let [top, bottom] = [ground - at * unit, ground - (at - 9.) * unit];
        format!("M{from} {top}H{to}V{bottom}H{from}Z")
    };
    let hanging = |left: f32, top: f32, low: f32| {
        let (left, right) = (x + left * unit, x + (left + 9.) * unit);
        let [top, bottom] = [ground - top * unit, ground - low * unit];
        let (soft, over) = (top + 4.5 * unit, top - 1.5 * unit);
        format!("M{left} {bottom}V{soft}C{left} {over} {right} {over} {right} {soft}V{bottom}Z")
    };
    [part(-6., 80., 12., 80.), hanging(-25., 58., 30.), arm(-25., -4., 39.), hanging(17., 68., 41.), arm(4., 26., 50.)]
        .concat()
}

/// The parts of a tree in blossom around its middle: how far aside, how far up, and how large.
const PETALS: [(f32, f32, f32); 7] = [
    (0., 0., 34.),
    (-38., 10., 26.),
    (38., 8., 28.),
    (-20., -22., 27.),
    (22., -24., 26.),
    (-60., 22., 16.),
    (62., 20., 17.),
];

fn blossom(x: f32, y: f32, large: f32) -> String {
    PETALS
        .map(|(aside, down, round)| ball(x + aside * large, y + down * large, round * large, round * large * 0.88))
        .concat()
}

/// What carries it.
fn trunk(x: f32, y: f32, large: f32) -> String {
    let at = |aside: f32, down: f32| format!("{} {}", x + aside * large, y + down * large);
    format!(
        "M{} 214C{} {} {}L{}L{}C{} {} {}L{}L{}C{} {} {} 214Z",
        x - 9. * large,
        at(-3., 60.),
        at(-6., 40.),
        at(-9., 32.),
        at(-34., 8.),
        at(-30., 5.),
        at(-12., 18.),
        at(-6., 22.),
        at(-2., 28.),
        at(6., 26.),
        at(30., 0.),
        at(34., 4.),
        at(8., 40.),
        x + 9. * large,
    )
}

/// A palm that leans `aside` on its way up.
fn palm(x: f32, ground: f32, tall: f32, aside: f32) -> String {
    let (top_x, top_y, unit) = (x + aside, ground - tall, tall / 120.);
    let stem = format!(
        "M{} {}C{} {} {} {} {} {top_y}L{} {top_y}C{} {} {} {} {} {}Z",
        x - 6. * unit,
        ground + 16.,
        x - 2. * unit,
        ground - tall * 0.4,
        top_x - aside * 0.35 - 3. * unit,
        ground - tall * 0.75,
        top_x - 3. * unit,
        top_x + 3. * unit,
        top_x - aside * 0.35 + 4. * unit,
        ground - tall * 0.7,
        x + 6. * unit,
        ground - tall * 0.35,
        x + 7. * unit,
        ground + 16.,
    );
    // To the side, up, and how far the tip hangs down.
    let leaves = [(58., 26., 14.), (50., 40., -16.), (34., 6., 40.), (24., 40., -36.)];
    let leaf = |(far, up, down): (f32, f32, f32), side: f32| {
        let to = |aside: f32, down: f32| format!("{} {}", top_x + aside * side * unit, top_y + down * unit);
        let tip = to(far, down);
        let (upper, lower) = (
            (to(far * 0.3, -up), to(far * 0.8, -up * 0.7 + down * 0.2)),
            (to(far * 0.72, -up * 0.2 + down * 0.2), to(far * 0.3, -up * 0.36)),
        );
        let start = to(0., 0.);
        if side > 0. {
            format!("M{start}C{} {} {tip}C{} {} {start}Z", upper.0, upper.1, lower.0, lower.1)
        } else {
            format!("M{start}C{} {} {tip}C{} {} {start}Z", lower.1, lower.0, upper.1, upper.0)
        }
    };
    let leaves: String = leaves.into_iter().flat_map(|one| [leaf(one, 1.), leaf(one, -1.)]).collect();
    stem + &leaves
}

/// A balloon with its basket.
fn balloon(x: f32, y: f32, round: f32) -> String {
    let at = |aside: f32, down: f32| format!("{} {}", x + aside * round, y + down * round);
    format!(
        "M{}C{} {} {}C{} {} {}C{} {} {}L{}L{}C{} {} {}ZM{}L{}L{}L{}Z",
        at(-1., 0.),
        at(-1., -0.56),
        at(-0.56, -1.),
        at(0., -1.),
        at(0.56, -1.),
        at(1., -0.56),
        at(1., 0.),
        at(1., 0.5),
        at(0.4, 0.9),
        at(0.2, 1.24),
        at(-0.2, 1.24),
        at(-0.2, 1.24),
        at(-0.4, 0.9),
        at(-1., 0.5),
        at(-1., 0.),
        at(-0.18, 1.36),
        at(0.18, 1.36),
        at(0.14, 1.66),
        at(-0.14, 1.66),
    )
}

/// The round tops of trees with leaves, side by side.
fn woods(step: f32, ground: f32, round: &[f32], from: f32) -> String {
    let count = ((WIDE + 10. - from) / step).ceil() as usize;
    let tree = |n: usize| {
        let (x, round) = (from + n as f32 * step, round[n % round.len()]);
        ball(x, ground - round * 0.55, round * 1.12, round)
            + &ball(x + step * 0.46, ground - round * 0.2, round * 0.8, round * 0.7)
    };
    (0..count).map(tree).collect()
}

/// Firs in groups, with room for the cabins between them.
fn snowy_firs() -> String {
    let one = |(left, tall): (f32, f32)| firs(WIDE * 2., tall * 0.62, 212., &[tall], left);
    [
        (34., 96.),
        (92., 128.),
        (176., 84.),
        (322., 104.),
        (374., 74.),
        (540., 118.),
        (704., 92.),
        (748., 134.),
        (926., 86.),
        (976., 122.),
        (1064., 78.),
        (1172., 112.),
        (1232., 90.),
    ]
    .map(one)
    .concat()
}

/// A row of fir trees standing at `ground`.
fn firs(step: f32, wide: f32, ground: f32, tall: &[f32], from: f32) -> String {
    let count = ((WIDE + 10. - from) / step).ceil() as usize;
    let tree = |n: usize| {
        let (left, tall) = (from + n as f32 * step, tall[n % tall.len()]);
        let x = |part: f32| left + wide * part;
        let y = |part: f32| ground - tall * part;
        format!(
            "M{left} {ground}L{} {}H{}L{} {}H{}L{} {}L{} {}H{}L{} {}H{}L{} {ground}Z",
            x(0.3),
            y(0.36),
            x(0.19),
            x(0.4),
            y(0.68),
            x(0.31),
            x(0.5),
            y(1.),
            x(0.69),
            y(0.68),
            x(0.6),
            x(0.81),
            y(0.36),
            x(0.7),
            x(1.),
        )
    };
    (0..count).map(tree).collect()
}

/// Where each tower begins, how wide its place is, and where its roof is.
fn places(wide: &[f32], tall: &[f32], from: f32) -> Vec<(usize, f32, f32, f32)> {
    let mut left = from;
    let mut places = Vec::new();
    while left < WIDE {
        let n = places.len();
        let width = wide[n % wide.len()];
        places.push((n, left, width, HIGH - tall[n % tall.len()]));
        left += width;
    }
    places
}

fn towers(wide: &[f32], tall: &[f32], from: f32) -> String {
    let tower =
        |(_, left, width, roof): (usize, f32, f32, f32)| format!("M{left} 240V{roof}H{}V240Z", left + width - 5.);
    places(wide, tall, from).into_iter().map(tower).collect()
}

/// The windows of those towers behind which somebody is up.
fn windows(wide: &[f32], tall: &[f32], from: f32) -> String {
    let mut lamps = String::new();
    for (n, left, _, roof) in places(wide, tall, from) {
        for (row, column) in (0..4).flat_map(|row| (0..3).map(move |column| (row, column))) {
            let top = roof + 14. + row as f32 * 20.;
            if (n * 7 + row * 5 + column * 3) % 4 == 0 && top + 2. < 226. {
                lamps.push_str(&format!("M{} {top}h7v9h-7Z", left + 12. + column as f32 * 16.));
            }
        }
    }
    lamps
}

/// Reads an outline as pictures on web pages have them. It knows the strokes that are used above, and no others.
fn outline(text: &str) -> Vec<Stroke> {
    let mut strokes = Vec::new();
    let (mut x, mut y) = (0., 0.);
    let mut start = (0., 0.);
    // Where the next curve starts out for, to go on smoothly.
    let mut ahead = (0., 0.);
    let mut rest = text;
    while let Some(kind) = rest.chars().next() {
        let end = rest[1..].find(|c: char| c.is_ascii_alphabetic()).map_or(rest.len(), |at| at + 1);
        let spaced = rest[1..end].replace('-', " -");
        let numbers: Vec<f32> = spaced.split([' ', ',']).filter_map(|number| number.parse().ok()).collect();
        rest = &rest[end..];
        let base = if kind.is_ascii_lowercase() { (x, y) } else { (0., 0.) };
        match (kind.to_ascii_uppercase(), numbers.as_slice()) {
            ('M', &[to_x, to_y]) => {
                (x, y) = (base.0 + to_x, base.1 + to_y);
                start = (x, y);
                strokes.push(Stroke::Move(x, y));
            }
            ('L', &[to_x, to_y]) => {
                (x, y) = (base.0 + to_x, base.1 + to_y);
                strokes.push(Stroke::Line(x, y));
            }
            ('H', &[to]) => {
                x = base.0 + to;
                strokes.push(Stroke::Line(x, y));
            }
            ('V', &[to]) => {
                y = base.1 + to;
                strokes.push(Stroke::Line(x, y));
            }
            ('C', &[a, b, c, d, to_x, to_y]) => {
                strokes.push(Stroke::Curve([a, b, c, d, to_x, to_y]));
                (x, y) = (to_x, to_y);
                ahead = (2. * x - c, 2. * y - d);
            }
            ('S', &[c, d, to_x, to_y]) => {
                strokes.push(Stroke::Curve([ahead.0, ahead.1, c, d, to_x, to_y]));
                (x, y) = (to_x, to_y);
                ahead = (2. * x - c, 2. * y - d);
            }
            ('Z', &[]) => {
                (x, y) = start;
                strokes.push(Stroke::Close);
            }
            _ => debug_assert!(false, "an outline has a stroke nobody can draw: {kind} {numbers:?}"),
        }
    }
    strokes
}

#[cfg(test)]
mod tests {
    use super::{HIGH, Stroke, View, WIDE};

    #[test]
    fn every_landscape_can_be_drawn() {
        for view in View::ALL {
            let land = view.land();
            assert!(!land.far.is_empty() && !land.near.is_empty(), "{}", view.name());
            for stroke in [&land.far, &land.lit, &land.near, &land.lamps].into_iter().flatten() {
                let ends = match *stroke {
                    Stroke::Move(x, y) | Stroke::Line(x, y) | Stroke::Curve([.., x, y]) => (x, y),
                    Stroke::Close => continue,
                };
                // Trees and towers begin a little outside, and may end there.
                assert!((-40. ..=WIDE + 120.).contains(&ends.0), "{}: {stroke:?}", view.name());
                assert!((0. ..=HIGH).contains(&ends.1), "{}: {stroke:?}", view.name());
            }
            for (part, name) in [(&land.far, "far"), (&land.near, "near")] {
                assert!(part.contains(&Stroke::Close), "{}: {name} is open", view.name());
            }
        }
        assert!(!View::City.land().lamps.is_empty() && !View::Roofs.land().lamps.is_empty());
    }

    #[test]
    fn a_server_nobody_chose_a_view_for_has_one_all_the_same() {
        let given: Vec<View> = (0..=u8::MAX)
            .map(|byte| {
                let mut id = [0; 32];
                id[1] = byte;
                View::given(&id)
            })
            .collect();
        assert!(!given.contains(&View::City), "that one is for our own places");
        // The new ones are only for those who choose them.
        assert!(View::ALL[..6].iter().filter(|view| **view != View::City).all(|view| given.contains(view)));
        assert!(!View::ALL[6..].iter().any(|view| given.contains(view)));
        for (number, view) in View::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(view.number()), number);
        }
    }
}
