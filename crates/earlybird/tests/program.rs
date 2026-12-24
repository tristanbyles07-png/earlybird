//! The program file itself, as every build makes it.

struct Program(Vec<u8>);

impl Program {
    fn read() -> Self {
        let program = Self(std::fs::read(env!("CARGO_BIN_EXE_earlybird")).unwrap());
        assert_eq!(&program.0[program.header()..][..4], b"PE\0\0");
        program
    }

    fn number(&self, place: usize) -> usize {
        u32::from_le_bytes(self.0[place..place + 4].try_into().unwrap()) as usize
    }

    fn header(&self) -> usize {
        self.number(0x3c)
    }

    /// What is in one of its sections.
    fn section(&self, name: &str) -> &[u8] {
        let header = self.header();
        let (count, optional) = (self.number(header + 6) & 0xffff, self.number(header + 20) & 0xffff);
        let mut sections = (0..count).map(|n| header + 24 + optional + n * 40);
        let place = sections.find(|at| self.0[*at..].starts_with(name.as_bytes())).expect("no such section");
        &self.0[self.number(place + 20)..][..self.number(place + 16)]
    }
}

/// Windows opens a terminal for a program that says it is a console one.
#[test]
fn no_terminal_opens_with_it() {
    let program = Program::read();
    assert_eq!(program.0[program.header() + 92], 2, "2 is a program with windows, 3 a console one");
}

/// Without these, the task manager and the firewall call it by its file.
#[test]
fn windows_knows_its_name_and_version() {
    let program = Program::read();
    let about = program.section(".rsrc");
    // Each name and its text are padded to a multiple of four bytes.
    let says = |name: &str, text: &str| {
        let wide = |text: &str| -> Vec<u8> { text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() };
        let (name, text) = (wide(name), wide(text));
        about.windows(name.len()).enumerate().filter(|(_, part)| **part == name).any(|(at, _)| {
            let rest = &about[at + name.len()..];
            rest.starts_with(&text) || rest[2..].starts_with(&text)
        })
    };
    assert!(says("FileDescription", "Earlybird") && says("ProductName", "Earlybird"));
    assert!(says("FileVersion", env!("CARGO_PKG_VERSION")) && says("ProductVersion", env!("CARGO_PKG_VERSION")));
}
