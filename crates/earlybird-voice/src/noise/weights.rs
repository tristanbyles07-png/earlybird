//! Reads the numbers of a network from its files as they were published: ONNX, packed with tar and gzip.

use std::collections::HashMap;
use std::io::Read;

use anyhow::{Context as _, Result, ensure};
use flate2::read::GzDecoder;

/// Unpacks an archive.
pub(super) fn unpack(archive: &[u8]) -> Result<Vec<u8>> {
    let mut files = Vec::new();
    GzDecoder::new(archive).read_to_end(&mut files)?;
    Ok(files)
}

/// The numbers in one of its files, by name.
pub(super) struct Weights<'a>(HashMap<&'a str, &'a [u8]>);

impl<'a> Weights<'a> {
    pub fn read(files: &'a [u8], name: &str) -> Result<Self> {
        let model = file(files, name).with_context(|| format!("the network has no {name}"))?;
        let mut all = HashMap::new();
        // What is in which field is written down in <https://github.com/onnx/onnx/blob/main/onnx/onnx.proto>.
        let graph = Fields(model).of(7).next().context("the network is damaged")?;
        let named = |tensor| Some((Fields(tensor).text(8)?, tensor));
        let constant = |node| Some((Fields(node).text(2)?, Fields(Fields(node).of(5).next()?).of(5).next()?));
        for (name, tensor) in Fields(graph).of(5).filter_map(named).chain(Fields(graph).of(1).filter_map(constant)) {
            if let Some(numbers) = Fields(tensor).of(9).next() {
                all.insert(name, numbers);
            }
        }
        Ok(Self(all))
    }

    /// There have to be `count` of them, as it is a mistake of ours otherwise.
    pub fn get(&self, name: &str, count: usize) -> Result<Vec<f32>> {
        let numbers = self.0.get(name).with_context(|| format!("the network has no {name}"))?;
        ensure!(numbers.len() == count * 4, "{name} is {} bytes, not {}", numbers.len(), count * 4);
        Ok(numbers.as_chunks().0.iter().map(|bytes| f32::from_le_bytes(*bytes)).collect())
    }

    /// The same for a table that is kept row by row. This gives it column by column.
    pub fn columns(&self, name: &str, rows: usize, columns: usize) -> Result<Vec<f32>> {
        let numbers = self.get(name, rows * columns)?;
        Ok((0..columns).flat_map(|column| numbers[column..].iter().step_by(columns)).copied().collect())
    }
}

/// Finds a file in a tar archive. Each has 512 bytes before it, that start with its name and have its length at 124 in
/// octal digits, and takes up a multiple of 512.
fn file<'a>(mut files: &'a [u8], name: &str) -> Option<&'a [u8]> {
    loop {
        let (about, rest) = files.split_at_checked(512)?;
        let path = about[..100].split(|byte| *byte == 0).next()?;
        let length = str::from_utf8(&about[124..135]).ok()?;
        let length = usize::from_str_radix(length.trim_matches(['\0', ' ']), 8).ok()?;
        if path.ends_with(name.as_bytes()) {
            return rest.get(..length);
        }
        files = rest.get(length.next_multiple_of(512)..)?;
    }
}

/// The fields of a protocol buffer that hold bytes, with their numbers.
#[derive(Clone, Copy)]
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn of(self, number: u64) -> impl Iterator<Item = &'a [u8]> {
        self.filter(move |(field, _)| *field == number).map(|(_, bytes)| bytes)
    }

    fn text(self, number: u64) -> Option<&'a str> {
        str::from_utf8(self.of(number).next()?).ok()
    }

    /// Seven bits in each byte, the lowest first. The eighth says whether there are more.
    fn number(&mut self) -> Option<u64> {
        let mut number = 0;
        for place in (0..64).step_by(7) {
            let (byte, rest) = self.0.split_first()?;
            self.0 = rest;
            number |= u64::from(byte & 127) << place;
            if byte & 128 == 0 {
                return Some(number);
            }
        }
        None
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u64, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let key = self.number()?;
            let length = match key & 7 {
                0 => {
                    self.number()?;
                    0
                }
                1 => 8,
                2 => self.number()?.try_into().ok()?,
                5 => 4,
                _ => return None,
            };
            let (bytes, rest) = self.0.split_at_checked(length)?;
            self.0 = rest;
            if key & 7 == 2 {
                return Some((key >> 3, bytes));
            }
        }
    }
}
