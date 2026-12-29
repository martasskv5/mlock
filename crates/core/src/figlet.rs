//! Big letters made of small characters, from the fonts of the program `figlet`.

use std::{
    collections::BTreeMap,
    fmt, fs, io,
    path::{Path, PathBuf},
};

/// Where the packages of `figlet` and `toilet` install fonts.
const DIRS: [&str; 4] = [
    "/usr/local/share/figlet",
    "/usr/share/figlet",
    "/usr/share/figlet/fonts",
    "/usr/share/figlet-fonts",
];
const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_HEIGHT: usize = 64;
/// The characters after ASCII that every font has, in the order of the file.
const GERMAN: [char; 7] = ['Ä', 'Ö', 'Ü', 'ä', 'ö', 'ü', 'ß'];

#[derive(Debug, Clone, PartialEq)]
pub struct Figlet {
    height: usize,
    /// The rows of every letter, each as wide as the others.
    letters: BTreeMap<char, Vec<String>>,
}

#[derive(Debug)]
pub enum FigletError {
    NotFound,
    Read(io::Error),
    Compressed,
    Invalid,
}

impl fmt::Display for FigletError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "it is not installed"),
            Self::Read(error) => write!(f, "{error}"),
            Self::Compressed => write!(f, "it is compressed; unzip it first"),
            Self::Invalid => write!(f, "it is not a figlet font"),
        }
    }
}

impl std::error::Error for FigletError {}

impl Figlet {
    /// `font` is a path, or the name of an installed font, also with other capitals, spaces or dashes.
    pub fn load(font: &str, home: Option<&Path>) -> Result<Self, FigletError> {
        let path = if font.contains('/') {
            font.into()
        } else {
            let own = home.map(|home| home.join(".local/share/figlet"));
            let dirs = own.into_iter().chain(DIRS.map(PathBuf::from));
            find(font, dirs).ok_or(FigletError::NotFound)?
        };
        let metadata = fs::metadata(&path).map_err(FigletError::Read)?;
        if !metadata.is_file() || metadata.len() > MAX_FILE {
            return Err(FigletError::Invalid);
        }
        Self::parse(&fs::read(path).map_err(FigletError::Read)?)
    }

    fn parse(bytes: &[u8]) -> Result<Self, FigletError> {
        if bytes.starts_with(b"PK") {
            return Err(FigletError::Compressed);
        }
        // Old fonts are in Latin-1.
        let text = std::str::from_utf8(bytes).map_or_else(
            |_| bytes.iter().map(|&byte| char::from(byte)).collect(),
            str::to_owned,
        );
        let mut lines = text.lines();
        let header = lines.next().and_then(|line| line.strip_prefix("flf2a"));
        let mut header = header.ok_or(FigletError::Invalid)?.split_whitespace();
        let mut next = || header.next().ok_or(FigletError::Invalid);
        let blank = next()?.chars().next().ok_or(FigletError::Invalid)?;
        let mut number = || next()?.parse::<i64>().map_err(|_| FigletError::Invalid);
        let height = usize::try_from(number()?).map_err(|_| FigletError::Invalid)?;
        let (_baseline, _max_length, _layout) = (number()?, number()?, number()?);
        let comments = usize::try_from(number()?).map_err(|_| FigletError::Invalid)?;
        if !(1..=MAX_HEIGHT).contains(&height) {
            return Err(FigletError::Invalid);
        }
        let mut lines = lines.skip(comments);
        let mut read = || {
            let rows: Vec<_> = lines.by_ref().take(height).collect();
            (rows.len() == height).then(|| letter(&rows, blank))
        };
        let mut letters = BTreeMap::new();
        for c in (' '..='~').chain(GERMAN) {
            // Some fonts end early.
            let Some(rows) = read() else { break };
            letters.insert(c, rows);
        }
        if letters.is_empty() {
            return Err(FigletError::Invalid);
        }
        // The rest is not read: each has a line with its code in front.
        Ok(Self { height, letters })
    }

    /// Returns `text` in big letters, or `None` if the font has none of them. Letters stand side by
    /// side in their full width.
    pub fn render(&self, text: &str) -> Option<String> {
        let rows: Vec<_> = text
            .lines()
            .flat_map(|line| self.render_line(line))
            .collect();
        (!rows.is_empty()).then(|| rows.join("\n"))
    }

    fn render_line(&self, line: &str) -> Vec<String> {
        let letters: Vec<_> = line.chars().filter_map(|c| self.letters.get(&c)).collect();
        let is_blank = |row: &str| row.chars().all(char::is_whitespace);
        // As high as any digit, so that a clock does not jump.
        let digits = '0'..='9';
        let has_digit = line.chars().any(|c| digits.contains(&c));
        let counted: Vec<_> = digits
            .filter(|_| has_digit)
            .filter_map(|c| self.letters.get(&c))
            .chain(letters.iter().copied())
            .collect();
        let is_used = |row: &usize| counted.iter().any(|letter| !is_blank(&letter[*row]));
        let Some(first) = (0..self.height).find(is_used) else {
            return Vec::new();
        };
        let last = (0..self.height).rev().find(is_used).unwrap_or(first);
        let rows: Vec<Vec<char>> = (first..=last)
            .map(|row| letters.iter().flat_map(|l| l[row].chars()).collect())
            .collect();
        // Blank columns at the sides would push the text off its place.
        let is_used = |x: &usize| rows.iter().any(|row| !row[*x].is_whitespace());
        let width = rows[0].len();
        let Some(left) = (0..width).find(is_used) else {
            return Vec::new();
        };
        let right = (0..width).rev().find(is_used).unwrap_or(left);
        rows.iter()
            .map(|row| row[left..=right].iter().collect())
            .collect()
    }
}

/// Removes the end marks, and makes all rows equally wide.
fn letter(rows: &[&str], blank: char) -> Vec<String> {
    let rows: Vec<_> = rows
        .iter()
        .map(|row| {
            let row = row.trim_end();
            let mark = row.chars().next_back().unwrap_or(' ');
            row.trim_end_matches(mark)
        })
        .collect();
    let width = rows.iter().map(|row| row.chars().count()).max();
    rows.iter()
        .map(|row| {
            let row = row.replace([blank, '\t'], " ");
            format!("{row:<width$}", width = width.unwrap_or(0))
        })
        .collect()
}

fn find(name: &str, dirs: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    let simplify = |name: &str| {
        name.chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let wanted = simplify(name.strip_suffix(".flf").unwrap_or(name));
    dirs.filter_map(|dir| fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten())
        .map(|entry| entry.path())
        .find(|path| {
            path.extension().is_some_and(|extension| extension == "flf")
                && path
                    .file_stem()
                    .is_some_and(|stem| simplify(&stem.to_string_lossy()) == wanted)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two comment lines, `#` as blank, and four rows: the first and the last are empty.
    fn font() -> String {
        let mut font = "flf2a# 4 2 9 0 2 0\nMade for\nthis test\n".to_owned();
        for c in ' '..='~' {
            let rows = match c {
                ' ' => ["##", "##", "##", "##"],
                '1' => ["  ", " █", " █", "  "],
                '2' => ["   ", "▀█ ", "█▄@", "   "],
                'g' => ["  ", "/\\", "\\|", "_/"],
                _ => ["", "", "", ""],
            };
            // The last row has two end marks. `2` ends with another mark, because it contains `@`.
            let mark = if c == '2' { "$" } else { "@" };
            for (i, row) in rows.iter().enumerate() {
                font += &format!("{row}{}\n", mark.repeat(if i == 3 { 2 } else { 1 }));
            }
        }
        font
    }

    #[test]
    fn puts_letters_side_by_side() {
        let font = Figlet::parse(font().as_bytes()).unwrap();
        // Without the empty rows, and the blank column on the left.
        assert_eq!(font.render("1 2").unwrap(), "█  ▀█ \n█  █▄@");
        assert_eq!(font.render("g").unwrap(), "/\\\n\\|\n_/");
        // Digits keep their height, whatever is next to them.
        assert_eq!(font.render("1g").unwrap().lines().count(), 3);
        assert_eq!(font.render("1\n1").unwrap(), "█\n█\n█\n█");
        for nothing in ["", " ", "é", "x"] {
            assert_eq!(font.render(nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn refuses_other_files() {
        for bad in [
            &b""[..],
            b"flf2a$ 0 0 9 0 0\n",
            b"flf2a$ 9999 0 9 0 0\n",
            b"flf2a$ 2 1 9 0 -1\n",
            b"flf2a$ 2 1 9 0 0\n@\n",
            b"tlf2a$ 2 1 9 0 0\n@\n@@\n",
        ] {
            assert!(matches!(Figlet::parse(bad), Err(FigletError::Invalid)));
        }
        let zip = Figlet::parse(b"PK\x03\x04");
        assert!(matches!(zip, Err(FigletError::Compressed)));
        // Latin-1
        let mut latin = font().replace(['█', '▀', '▄'], "x").into_bytes();
        latin.extend(b"\xc4@\n@\n@\n@@\n");
        let latin = Figlet::parse(&latin).unwrap();
        assert_eq!(latin.render("Ä").unwrap(), "Ä");
    }

    #[test]
    fn finds_fonts_by_similar_names() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("ANSI Shadow.flf"), font()).unwrap();
        let dirs = || [dir.path().join("missing"), dir.path().to_owned()].into_iter();
        for name in ["ANSI Shadow", "ansi-shadow", "ANSI Shadow.flf"] {
            assert!(find(name, dirs()).is_some(), "{name}");
        }
        assert!(find("ANSI", dirs()).is_none());
        let path = dir.path().join("ANSI Shadow.flf");
        assert!(Figlet::load(path.to_str().unwrap(), None).is_ok());
        let missing = Figlet::load("no such font at all", None);
        assert!(matches!(missing, Err(FigletError::NotFound)));
    }
}
