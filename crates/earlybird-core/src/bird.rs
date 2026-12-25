//! The bird someone goes by. What each number stands for is up to whoever draws it: here they are only kept.

use serde::{Deserialize, Serialize};

/// What one can choose about a bird, in the order it travels. New ones go at the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Kind,
    Colour,
    Hat,
    Glasses,
    Extra,
    Feathers,
    Feet,
    Eyes,
    Beak,
    Markings,
    EyeColour,
    FeatherColour,
    BeakColour,
}

/// How many parts this version knows.
const PARTS: usize = Part::BeakColour as usize + 1;

/// A bird, by the number of what was chosen for each part. 0 is what it has by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "Vec<u8>", into = "Vec<u8>")]
pub struct Bird {
    /// They would rather be seen by their photo. The bird then has it for a face.
    pub picture: bool,
    parts: [u8; PARTS],
}

impl Bird {
    pub fn get(&self, part: Part) -> usize {
        usize::from(self.parts[part as usize])
    }

    #[must_use]
    pub fn with(mut self, part: Part, choice: usize) -> Self {
        self.parts[part as usize] = u8::try_from(choice).unwrap_or(0);
        self
    }

    /// The same bird, with their photo for a face or without.
    #[must_use]
    pub fn with_picture(self, picture: bool) -> Self {
        Self { picture, ..self }
    }
}

/// It travels as a row of numbers, so that a later version can add parts: whoever does not know them leaves them out.
impl From<Bird> for Vec<u8> {
    fn from(bird: Bird) -> Self {
        [&[u8::from(bird.picture)], &bird.parts[..]].concat()
    }
}

impl From<Vec<u8>> for Bird {
    fn from(row: Vec<u8>) -> Self {
        let mut row = row.into_iter();
        let mut bird = Self { picture: row.next().unwrap_or(0) & 1 == 1, ..Self::default() };
        bird.parts.iter_mut().zip(row).for_each(|(part, choice)| *part = choice);
        bird
    }
}

#[cfg(test)]
mod tests {
    use super::{Bird, PARTS, Part};

    #[test]
    fn a_bird_of_another_version_can_be_read() {
        let bird = Bird { picture: true, ..Bird::default() }.with(Part::Kind, 3).with(Part::BeakColour, 5);
        let bytes = postcard::to_stdvec(&bird).unwrap();
        assert_eq!(postcard::from_bytes::<Bird>(&bytes).unwrap(), bird);
        // With parts that we do not know, and without some that we do.
        let mut row = Vec::from(bird);
        assert_eq!(row.len(), PARTS + 1);
        row.extend([9, 9]);
        assert_eq!(Bird::from(row.clone()), bird);
        row.truncate(4);
        assert_eq!(Bird::from(row), Bird { picture: true, ..Bird::default() }.with(Part::Kind, 3));
        assert_eq!(Bird::from(Vec::new()), Bird::default());
        assert_eq!(bird.with(Part::Hat, 4000).get(Part::Hat), 0);
    }
}
