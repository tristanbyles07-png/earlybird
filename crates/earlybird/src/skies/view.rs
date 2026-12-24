//! The six views: what is in the sky, and the land in front of it. Every server has one of them.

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

impl View {
    /// In the order they are numbered in what copies tell each other: a new one goes last.
    pub const ALL: [Self; 6] = [Self::Hills, Self::Peaks, Self::Roofs, Self::Pines, Self::City, Self::Sea];
    /// Those a server may have without anyone choosing. The city is what our own places have.
    const GIVEN: [Self; 5] = [Self::Hills, Self::Peaks, Self::Roofs, Self::Pines, Self::Sea];

    pub fn name(self) -> &'static str {
        match self {
            Self::Hills => "Hills at dawn",
            Self::Peaks => "Peaks at noon",
            Self::Roofs => "Rooftops at dusk",
            Self::Pines => "Pines and northern lights",
            Self::City => "City at midnight",
            Self::Sea => "Sea after rain",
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

static LANDS: LazyLock<[Land; 6]> = LazyLock::new(|| {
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
    ]
});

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
        assert!(View::ALL.iter().filter(|view| **view != View::City).all(|view| given.contains(view)));
        for (number, view) in View::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(view.number()), number);
        }
    }
}
