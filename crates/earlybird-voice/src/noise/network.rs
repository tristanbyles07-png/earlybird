//! The network of strong noise cancelling: DeepFilterNet3, by Hendrik Schröter and others, as it was trained and
//! published (<https://github.com/Rikorose/DeepFilterNet>). Every 10 ms it takes in what was heard and says what of it
//! is a voice.
//!
//! What goes through it are maps: 64 numbers (channels) for each pitch or band of pitches, one pitch after another.

use std::collections::VecDeque;
use std::ops::Range;

use anyhow::Result;

use super::weights::{Weights, unpack};

/// All pitches are in one of these.
pub(super) const BANDS: usize = 32;
/// The pitches up to 4.8 kHz, which are looked at one by one.
pub(super) const LOW: usize = 96;
/// Moments (10 ms) that a voice's low pitches are put together from.
pub(super) const MOMENTS: usize = 5;
const CHANNELS: usize = 64;
const HALF: usize = CHANNELS / 2;
/// How many numbers each layer that remembers does so with.
const MEMORY: usize = 256;
/// How many numbers stand for all that is heard in a moment.
const SUMMARY: usize = 512;

/// What of a moment is a voice. It is about the one before the last two, as that takes knowing what follows.
pub(super) struct Voice {
    /// How much of each band.
    pub bands: [f32; BANDS],
    /// The low pitches are made anew: how much of the last moments, the oldest first, as complex numbers.
    pub low: Vec<[[f32; 2]; MOMENTS]>,
}

pub(super) struct Network {
    encoder: Encoder,
    gains: Gains,
    filter: Filter,
}

/// What the network remembers of what one microphone has heard.
pub(super) struct Memory {
    /// The last moments, the oldest first. Low pitches are complex numbers.
    bands: [[f32; BANDS]; 3],
    low: [[[f32; LOW]; 2]; 3],
    low_maps: VecDeque<Vec<f32>>,
    encoder: [f32; MEMORY],
    gains: [[f32; MEMORY]; 2],
    filter: [[f32; MEMORY]; 2],
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            bands: [[0.0; BANDS]; 3],
            low: [[[0.0; LOW]; 2]; 3],
            low_maps: vec![vec![0.0; LOW * CHANNELS]; MOMENTS].into(),
            encoder: [0.0; MEMORY],
            gains: [[0.0; MEMORY]; 2],
            filter: [[0.0; MEMORY]; 2],
        }
    }
}

impl Network {
    /// `archive` is the file as published.
    pub fn load(archive: &[u8]) -> Result<Self> {
        let files = unpack(archive)?;
        Ok(Self {
            encoder: Encoder::load(&Weights::read(&files, "/enc.onnx")?)?,
            gains: Gains::load(&Weights::read(&files, "/erb_dec.onnx")?)?,
            filter: Filter::load(&Weights::read(&files, "/df_dec.onnx")?)?,
        })
    }

    /// Takes in how loud each band is and what the low pitches are, both compared with how they usually are.
    ///
    /// The original leaves out parts of this when a voice is very clear or not there at all. That saves some work, but
    /// it is heard: with a hiss 15 dB below a voice, what was left was 11 dB below it instead of 22.
    pub fn hear(&self, bands: [f32; BANDS], low: &[[f32; 2]; LOW], memory: &mut Memory) -> Voice {
        memory.bands.rotate_left(1);
        memory.bands[2] = bands;
        memory.low.rotate_left(1);
        memory.low[2] = [low.map(|[real, _]| real), low.map(|[_, imaginary]| imaginary)];
        let Heard { maps, low_map, summary } = self.encoder.run(memory);
        memory.low_maps.pop_front();
        memory.low_maps.push_back(low_map);
        let bands = self.gains.run(&summary, &maps, &mut memory.gains);
        Voice { bands, low: self.filter.run(&summary, &memory.low_maps, &mut memory.filter) }
    }
}

/// What the first part of the network makes of a moment.
struct Heard {
    /// Of the bands: all 32, 16 pairs, and 8 fours, twice.
    maps: [Vec<f32>; 4],
    low_map: Vec<f32>,
    summary: Vec<f32>,
}

struct Encoder {
    bands: Look,
    bands_bias: Vec<f32>,
    band_layers: [Separable; 3],
    low: [Look; 2],
    low_mix: Mix,
    low_layer: Separable,
    low_summary: Grouped,
    inward: Grouped,
    remember: Gru,
    outward: Grouped,
}

impl Encoder {
    fn load(from: &Weights) -> Result<Self> {
        let low = from.columns("df_conv0.1.weight", CHANNELS, 9)?;
        // One half of the channels for the real parts, and one for the imaginary ones.
        let half = |half: usize| {
            Look(low.as_chunks::<HALF>().0.iter().skip(half).step_by(2).flatten().copied().collect::<Vec<_>>())
        };
        Ok(Self {
            bands: Look(from.columns("onnx::Conv_282", CHANNELS, 9)?),
            bands_bias: from.get("onnx::Conv_283", CHANNELS)?,
            band_layers: [
                Separable::load(from, ["erb_conv1.0.weight", "onnx::Conv_285", "onnx::Conv_286"])?,
                Separable::load(from, ["erb_conv2.0.weight", "onnx::Conv_288", "onnx::Conv_289"])?,
                Separable::load(from, ["erb_conv3.0.weight", "onnx::Conv_291", "onnx::Conv_292"])?,
            ],
            low: [half(0), half(1)],
            low_mix: Mix::load(from, ["onnx::Conv_294", "onnx::Conv_295"], CHANNELS)?,
            low_layer: Separable::load(from, ["df_conv1.0.weight", "onnx::Conv_297", "onnx::Conv_298"])?,
            low_summary: Grouped::load(from, "df_fc_emb.0.weight", 32, LOW / 2 * CHANNELS, SUMMARY)?,
            inward: Grouped::load(from, "emb_gru.linear_in.0.weight", 16, SUMMARY, MEMORY)?,
            remember: Gru::load(from, ["Constant_3", "Constant_4", "Constant_5"].map(of_gru).each_ref())?,
            outward: Grouped::load(from, "emb_gru.linear_out.0.weight", 16, MEMORY, SUMMARY)?,
        })
    }

    fn run(&self, memory: &mut Memory) -> Heard {
        let mut bands = self.bands_bias.repeat(BANDS);
        self.bands.add(memory.bands.each_ref().map(|moment| &moment[..]), &mut bands, 0..CHANNELS);
        rectify(&mut bands);
        let pairs = self.band_layers[0].run(&bands, 2);
        let fours = self.band_layers[1].run(&pairs, 2);
        let last = self.band_layers[2].run(&fours, 1);

        let mut low = vec![0.0; LOW * CHANNELS];
        for (part, look) in self.low.iter().enumerate() {
            let channels = part * CHANNELS / 2..(part + 1) * CHANNELS / 2;
            look.add(memory.low.each_ref().map(|moment| &moment[part][..]), &mut low, channels);
        }
        let low_map = self.low_mix.run(&low);

        let mut summary = self.low_summary.run(&self.low_layer.run(&low_map, 2));
        rectify(&mut summary);
        summary.iter_mut().zip(&last).for_each(|(sum, value)| *sum += value);
        let mut inward = self.inward.run(&summary);
        rectify(&mut inward);
        self.remember.run(&inward, &mut memory.encoder);
        let mut summary = self.outward.run(&memory.encoder);
        rectify(&mut summary);
        Heard { maps: [bands, pairs, fours, last], low_map, summary }
    }
}

/// The part that says how much of each band is a voice.
struct Gains {
    inward: Grouped,
    remember: [Gru; 2],
    outward: Grouped,
    /// From the maps of the first part, the last one first, and what follows each.
    shortcuts: [Shortcut; 4],
    layers: [Separable; 3],
    out: Vec<f32>,
    out_bias: Vec<f32>,
}

impl Gains {
    fn load(from: &Weights) -> Result<Self> {
        Ok(Self {
            inward: Grouped::load(from, "emb_gru.linear_in.0.weight", 16, SUMMARY, MEMORY)?,
            remember: [
                Gru::load(from, ["Constant_3", "Constant_4", "Constant_5"].map(of_gru).each_ref())?,
                Gru::load(from, ["Constant_9", "Constant_10", "Constant_11"].map(of_gru).each_ref())?,
            ],
            outward: Grouped::load(from, "emb_gru.linear_out.0.weight", 16, MEMORY, SUMMARY)?,
            shortcuts: [
                Shortcut::load(from, ["onnx::Conv_288", "onnx::Conv_289"])?,
                Shortcut::load(from, ["onnx::Conv_294", "onnx::Conv_295"])?,
                Shortcut::load(from, ["onnx::Conv_300", "onnx::Conv_301"])?,
                Shortcut::load(from, ["onnx::Conv_306", "onnx::Conv_307"])?,
            ],
            layers: [
                Separable::load(from, ["convt3.0.weight", "onnx::Conv_291", "onnx::Conv_292"])?,
                Separable::load(from, ["convt2.0.weight", "onnx::Conv_297", "onnx::Conv_298"])?,
                Separable::load(from, ["convt1.0.weight", "onnx::Conv_303", "onnx::Conv_304"])?,
            ],
            out: from.columns("onnx::Conv_309", CHANNELS, 3)?,
            out_bias: from.get("onnx::Conv_310", 1)?,
        })
    }

    fn run(&self, summary: &[f32], maps: &[Vec<f32>; 4], memory: &mut [[f32; MEMORY]; 2]) -> [f32; BANDS] {
        let mut inward = self.inward.run(summary);
        rectify(&mut inward);
        let [first, second] = memory;
        self.remember[0].run(&inward, first);
        self.remember[1].run(first, second);
        let mut map = self.outward.run(second);
        rectify(&mut map);

        // Back from 8 fours to 32 bands.
        let [bands, pairs, fours, last] = maps;
        self.shortcuts[0].add(last, &mut map);
        let mut map = self.layers[0].run(&map, 1);
        self.shortcuts[1].add(fours, &mut map);
        let mut map = self.layers[1].widen(&map);
        self.shortcuts[2].add(pairs, &mut map);
        let mut map = self.layers[2].widen(&map);
        self.shortcuts[3].add(bands, &mut map);
        std::array::from_fn(|band| {
            let near = |(place, weights): (_, &[f32; CHANNELS])| Some(dot(weights, neighbour(&map, band, place)?));
            let sum: f32 = self.out.as_chunks::<CHANNELS>().0.iter().enumerate().filter_map(near).sum();
            sigmoid(self.out_bias[0] + sum)
        })
    }
}

/// The part that puts the voice's low pitches together.
struct Filter {
    inward: Grouped,
    remember: [Gru; 2],
    skip: Grouped,
    outward: Grouped,
    /// For each moment and number wanted: how much of each of one half of the channels.
    direct: Vec<f32>,
    direct_mix: Mix,
}

/// Numbers wanted for each low pitch: one complex number for each moment.
const PARTS: usize = 2 * MOMENTS;

impl Filter {
    fn load(from: &Weights) -> Result<Self> {
        Ok(Self {
            inward: Grouped::load(from, "df_gru.linear_in.0.weight", 8, SUMMARY, MEMORY)?,
            remember: [
                Gru::load(from, ["onnx::GRU_291", "onnx::GRU_292", "onnx::GRU_293"])?,
                Gru::load(from, ["onnx::GRU_311", "onnx::GRU_312", "onnx::GRU_313"])?,
            ],
            skip: Grouped::load(from, "df_skip.weight", 16, SUMMARY, MEMORY)?,
            outward: Grouped::load(from, "df_out.0.weight", 16, MEMORY, LOW * PARTS)?,
            direct: from.columns("df_convp.1.weight", PARTS * HALF, MOMENTS)?,
            direct_mix: Mix::load(from, ["onnx::Conv_268", "onnx::Conv_269"], PARTS)?,
        })
    }

    fn run(
        &self,
        summary: &[f32],
        low_maps: &VecDeque<Vec<f32>>,
        memory: &mut [[f32; MEMORY]; 2],
    ) -> Vec<[[f32; 2]; MOMENTS]> {
        let mut inward = self.inward.run(summary);
        rectify(&mut inward);
        let [first, second] = memory;
        self.remember[0].run(&inward, first);
        self.remember[1].run(first, second);
        let mut sum = self.skip.run(summary);
        sum.iter_mut().zip(second).for_each(|(sum, value)| *sum += *value);
        let parts = self.outward.run(&sum);

        let mut direct = vec![0.0; LOW * PARTS];
        for (map, weights) in low_maps.iter().zip(self.direct.as_chunks::<HALF>().0.as_chunks::<PARTS>().0) {
            for (channels, parts) in map.as_chunks::<CHANNELS>().0.iter().zip(direct.as_chunks_mut::<PARTS>().0) {
                let halves = channels.as_chunks::<HALF>().0.iter().flat_map(|half| [half; PARTS / 2]);
                for ((part, weights), channels) in parts.iter_mut().zip(weights).zip(halves) {
                    *part += dot(weights, channels);
                }
            }
        }
        let direct = self.direct_mix.run(&direct);
        let sums: Vec<f32> = parts.iter().zip(&direct).map(|(part, direct)| part.tanh() + direct).collect();
        sums.as_chunks().0.as_chunks().0.to_vec()
    }
}

/// Adds the product of a table and a column of numbers to `y`. The table is kept column by column.
fn add_product(table: &[f32], x: &[f32], y: &mut [f32]) {
    let rows = y.len();
    debug_assert_eq!(table.len(), rows * x.len());
    // Four columns at once, as reading and writing `y` takes as long as working it out.
    let (fours, rest) = x.as_chunks::<4>();
    let (table, table_rest) = table.split_at(fours.len() * 4 * rows);
    for (x, columns) in fours.iter().zip(table.chunks_exact(4 * rows)) {
        let (a, b, c, d) =
            (&columns[..rows], &columns[rows..2 * rows], &columns[2 * rows..3 * rows], &columns[3 * rows..4 * rows]);
        for (row, y) in y.iter_mut().enumerate() {
            *y += x[0] * a[row] + x[1] * b[row] + x[2] * c[row] + x[3] * d[row];
        }
    }
    for (x, column) in rest.iter().zip(table_rest.chunks_exact(rows)) {
        y.iter_mut().zip(column).for_each(|(y, value)| *y += x * value);
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    // Eight sums, as the processor can work on that many at once.
    let mut sums = [0.0; 8];
    for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        sums.iter_mut().zip(a.iter().zip(b)).for_each(|(sum, (a, b))| *sum += a * b);
    }
    sums.iter().sum()
}

fn rectify(numbers: &mut [f32]) {
    numbers.iter_mut().for_each(|number| *number = number.max(0.0));
}

fn sigmoid(number: f32) -> f32 {
    1.0 / (1.0 + (-number).exp())
}

/// The channels of the pitch before one (0), of the one itself (1), or of the one after it (2), if there is one.
fn neighbour(map: &[f32], pitch: usize, place: usize) -> Option<&[f32; CHANNELS]> {
    map.as_chunks().0.get((pitch + place).checked_sub(1)?)
}

/// Looks at three pitches next to each other in three moments. For each of the nine: how much it counts in each channel.
struct Look(Vec<f32>);

impl Look {
    fn add(&self, moments: [&[f32]; 3], map: &mut [f32], channels: Range<usize>) {
        for (pitch, map) in map.as_chunks_mut::<CHANNELS>().0.iter_mut().enumerate() {
            let near = moments.map(|moment| {
                [0, 1, 2].map(|place| (pitch + place).checked_sub(1).and_then(|at| moment.get(at)).map_or(0.0, |x| *x))
            });
            add_product(&self.0, near.as_flattened(), &mut map[channels.clone()]);
        }
    }
}

/// Mixes the channels of each pitch.
struct Mix {
    table: Vec<f32>,
    bias: Vec<f32>,
}

impl Mix {
    fn load(from: &Weights, [table, bias]: [&str; 2], channels: usize) -> Result<Self> {
        Ok(Self { table: from.columns(table, channels, channels)?, bias: from.get(bias, channels)? })
    }

    fn run(&self, map: &[f32]) -> Vec<f32> {
        let channels = self.bias.len();
        let mut mixed = self.bias.repeat(map.len() / channels);
        for (map, mixed) in map.chunks_exact(channels).zip(mixed.chunks_exact_mut(channels)) {
            add_product(&self.table, map, mixed);
        }
        rectify(&mut mixed);
        mixed
    }
}

/// Looks at three pitches next to each other in each channel by itself, and then mixes the channels.
struct Separable {
    near: Vec<f32>,
    mix: Mix,
}

impl Separable {
    fn load(from: &Weights, [near, table, bias]: [&str; 3]) -> Result<Self> {
        Ok(Self { near: from.columns(near, CHANNELS, 3)?, mix: Mix::load(from, [table, bias], CHANNELS)? })
    }

    /// Makes a map of every pitch, or of every second one.
    fn run(&self, map: &[f32], step: usize) -> Vec<f32> {
        let mut out = vec![0.0; map.len() / step];
        for (pitch, out) in out.as_chunks_mut::<CHANNELS>().0.iter_mut().enumerate() {
            for (place, weights) in self.near.as_chunks::<CHANNELS>().0.iter().enumerate() {
                if let Some(channels) = neighbour(map, pitch * step, place) {
                    out.iter_mut().zip(weights.iter().zip(channels)).for_each(|(out, (weight, x))| *out += weight * x);
                }
            }
        }
        self.mix.run(&out)
    }

    /// The other way round: makes a map of twice as many pitches.
    fn widen(&self, map: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; map.len() * 2];
        for (pitch, channels) in map.as_chunks::<CHANNELS>().0.iter().enumerate() {
            for (place, weights) in self.near.as_chunks::<CHANNELS>().0.iter().enumerate() {
                let to =
                    (pitch * 2 + place).checked_sub(1).and_then(|to| out.as_chunks_mut::<CHANNELS>().0.get_mut(to));
                if let Some(out) = to {
                    out.iter_mut().zip(weights.iter().zip(channels)).for_each(|(out, (weight, x))| *out += weight * x);
                }
            }
        }
        self.mix.run(&out)
    }
}

/// Takes a map past the layers between.
struct Shortcut {
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl Shortcut {
    fn load(from: &Weights, [weights, bias]: [&str; 2]) -> Result<Self> {
        Ok(Self { weights: from.get(weights, CHANNELS)?, bias: from.get(bias, CHANNELS)? })
    }

    fn add(&self, from: &[f32], to: &mut [f32]) {
        for (from, to) in from.as_chunks::<CHANNELS>().0.iter().zip(to.as_chunks_mut::<CHANNELS>().0) {
            let weights = self.weights.iter().zip(&self.bias);
            for ((to, from), (weight, bias)) in to.iter_mut().zip(from).zip(weights) {
                *to += (weight * from + bias).max(0.0);
            }
        }
    }
}

/// Makes each part of its result out of a part of what goes in.
struct Grouped {
    tables: Vec<f32>,
    groups: usize,
    out: usize,
}

impl Grouped {
    fn load(from: &Weights, name: &str, groups: usize, into: usize, out: usize) -> Result<Self> {
        Ok(Self { tables: from.get(name, into * out / groups)?, groups, out })
    }

    fn run(&self, x: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; self.out];
        let tables = self.tables.chunks_exact(self.tables.len() / self.groups);
        let parts = x.chunks_exact(x.len() / self.groups).zip(out.chunks_exact_mut(self.out / self.groups));
        tables.zip(parts).for_each(|(table, (x, out))| add_product(table, x, out));
        out
    }
}

/// A layer that remembers: a gated recurrent unit.
struct Gru {
    /// What to do with what goes in, and with what is remembered: whether to keep that, how much of it to use for what
    /// is new, and what is new.
    input: Vec<f32>,
    memory: Vec<f32>,
    bias: Vec<f32>,
}

/// What the layers that remember are called in two of the files.
fn of_gru(name: &str) -> String {
    format!("/emb_gru/{name}_output_0")
}

impl Gru {
    fn load(from: &Weights, [input, memory, bias]: [impl AsRef<str>; 3]) -> Result<Self> {
        Ok(Self {
            input: from.columns(input.as_ref(), 3 * MEMORY, MEMORY)?,
            memory: from.columns(memory.as_ref(), 3 * MEMORY, MEMORY)?,
            bias: from.get(bias.as_ref(), 6 * MEMORY)?,
        })
    }

    /// What it remembers is also its result.
    fn run(&self, x: &[f32], memory: &mut [f32; MEMORY]) {
        let mut sums = self.bias.clone();
        let (input, remembered) = sums.split_at_mut(3 * MEMORY);
        add_product(&self.input, x, input);
        add_product(&self.memory, memory, remembered);
        for (n, value) in memory.iter_mut().enumerate() {
            let keep = sigmoid(input[n] + remembered[n]);
            let used = sigmoid(input[MEMORY + n] + remembered[MEMORY + n]);
            let new = (input[2 * MEMORY + n] + used * remembered[2 * MEMORY + n]).tanh();
            *value = keep * *value + (1.0 - keep) * new;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers are those of the original, to which this came as close as rounding allows: what was left of recorded
    /// speech differed by a hundred-thousandth at most.
    #[test]
    fn it_works_out_what_the_original_does() {
        let network = Network::load(super::super::ARCHIVE).unwrap();
        let mut memory = Memory::default();
        let wave = |n: usize, pitch: usize, speed: f32| ((n * 31 + pitch * 7) as f32 * speed).sin();
        let voices: Vec<Voice> = (0..20)
            .map(|n| {
                let bands = std::array::from_fn(|band| wave(n, band, 0.37));
                network.hear(
                    bands,
                    &std::array::from_fn(|pitch| [wave(n, pitch, 0.11), wave(n, pitch, 0.23)]),
                    &mut memory,
                )
            })
            .collect();
        let of = |n: usize| {
            let Voice { bands, low } = &voices[n];
            [bands[0], bands[12], bands[31], low[0][4][0], low[20][2][1], low[95][0][0]]
        };
        let original = [
            (0, [0.233_026, 0.431_741, 0.026_750, 0.015_908, 0.001_599, -0.000_545]),
            (19, [0.172_851, 0.156_692, 0.353_444, 0.038_924, 0.000_431, -0.000_670]),
        ];
        for (n, numbers) in original {
            let close = of(n).iter().zip(numbers).all(|(ours, original): (&f32, f32)| (ours - original).abs() < 1e-5);
            assert!(close, "{:?} instead of {numbers:?}", of(n));
        }
    }
}
