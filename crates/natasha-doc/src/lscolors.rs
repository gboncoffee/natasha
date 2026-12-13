//! The colors `ls --color` gives the names of files: as `$LS_COLORS` says
//! (see `dircolors`), or else as GNU's database of colors says by default.
//! Each name is colored by what it is (a directory, a link, a file anyone
//! can run…), a file by the end of its name (`*.png`), as `ls` does.

use std::collections::HashMap;

use crate::listing::{Entry, Kind};

/// A color of a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Color {
    /// One of the 16 colors of a terminal (0–7, then their bright ones).
    Ansi(u8),
    /// One of the 256 colors of xterm.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// How text shows, as SGR codes (`01;34`) say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Sgr {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Its colors swapped.
    pub reverse: bool,
}

impl Sgr {
    /// The look SGR codes give (`01;34`, `38;5;208`, `38;2;255;0;0`): the
    /// codes of colors, bold, italic, underline, reverse and strike; the
    /// others are let be.
    pub fn parse(codes: &str) -> Sgr {
        let nums: Vec<u32> = codes.split(';').map(|c| c.trim().parse().unwrap_or(0)).collect();
        let mut s = Sgr::default();
        let mut i = 0;
        while i < nums.len() {
            match nums[i] {
                0 => s = Sgr::default(),
                1 => s.bold = true,
                3 => s.italic = true,
                4 => s.underline = true,
                7 => s.reverse = true,
                9 => s.strike = true,
                22 => s.bold = false,
                23 => s.italic = false,
                24 => s.underline = false,
                27 => s.reverse = false,
                29 => s.strike = false,
                n @ 30..=37 => s.fg = Some(Color::Ansi((n - 30) as u8)),
                39 => s.fg = None,
                n @ 40..=47 => s.bg = Some(Color::Ansi((n - 40) as u8)),
                49 => s.bg = None,
                n @ 90..=97 => s.fg = Some(Color::Ansi((n - 90 + 8) as u8)),
                n @ 100..=107 => s.bg = Some(Color::Ansi((n - 100 + 8) as u8)),
                n @ (38 | 48) => {
                    let byte = |k: usize| nums.get(k).map(|&v| v.min(255) as u8);
                    let color = match nums.get(i + 1) {
                        Some(5) => {
                            let c = byte(i + 2).map(Color::Indexed);
                            i += 2;
                            c
                        }
                        Some(2) => {
                            let c = match (byte(i + 2), byte(i + 3), byte(i + 4)) {
                                (Some(r), Some(g), Some(b)) => Some(Color::Rgb(r, g, b)),
                                _ => None,
                            };
                            i += 4;
                            c
                        }
                        _ => None,
                    };
                    if n == 38 {
                        s.fg = color;
                    } else {
                        s.bg = color;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        s
    }
}

/// GNU's database of colors, as `dircolors -b` gives it for a terminal of
/// colors: what `ls --color` shows without `$LS_COLORS`.
pub const DEFAULT: &str = "rs=0:di=01;34:ln=01;36:mh=00:pi=40;33:so=01;35:do=01;35:bd=40;33;01:cd=40;33;01:or=40;31;01:mi=00:su=37;41:sg=30;43:ca=00:tw=30;42:ow=34;42:st=37;44:ex=01;32:\
*.7z=01;31:*.ace=01;31:*.alz=01;31:*.apk=01;31:*.arc=01;31:*.arj=01;31:*.bz=01;31:*.bz2=01;31:*.cab=01;31:*.cpio=01;31:*.crate=01;31:*.deb=01;31:*.drpm=01;31:*.dwm=01;31:*.dz=01;31:*.ear=01;31:*.egg=01;31:*.esd=01;31:*.gz=01;31:*.jar=01;31:*.lha=01;31:*.lrz=01;31:*.lz=01;31:*.lz4=01;31:*.lzh=01;31:*.lzma=01;31:*.lzo=01;31:*.pyz=01;31:*.rar=01;31:*.rpm=01;31:*.rz=01;31:*.sar=01;31:*.swm=01;31:*.t7z=01;31:*.tar=01;31:*.taz=01;31:*.tbz=01;31:*.tbz2=01;31:*.tgz=01;31:*.tlz=01;31:*.txz=01;31:*.tz=01;31:*.tzo=01;31:*.tzst=01;31:*.udeb=01;31:*.war=01;31:*.whl=01;31:*.wim=01;31:*.xz=01;31:*.z=01;31:*.zip=01;31:*.zoo=01;31:*.zst=01;31:\
*.avif=01;35:*.jpg=01;35:*.jpeg=01;35:*.jxl=01;35:*.mjpg=01;35:*.mjpeg=01;35:*.gif=01;35:*.bmp=01;35:*.pbm=01;35:*.pgm=01;35:*.ppm=01;35:*.tga=01;35:*.xbm=01;35:*.xpm=01;35:*.tif=01;35:*.tiff=01;35:*.png=01;35:*.svg=01;35:*.svgz=01;35:*.mng=01;35:*.pcx=01;35:*.mov=01;35:*.mpg=01;35:*.mpeg=01;35:*.m2v=01;35:*.mkv=01;35:*.webm=01;35:*.webp=01;35:*.ogm=01;35:*.mp4=01;35:*.m4v=01;35:*.mp4v=01;35:*.vob=01;35:*.qt=01;35:*.nuv=01;35:*.wmv=01;35:*.asf=01;35:*.rm=01;35:*.rmvb=01;35:*.flc=01;35:*.avi=01;35:*.fli=01;35:*.flv=01;35:*.gl=01;35:*.dl=01;35:*.xcf=01;35:*.xwd=01;35:*.yuv=01;35:*.cgm=01;35:*.emf=01;35:*.ogv=01;35:*.ogx=01;35:\
*.aac=00;36:*.au=00;36:*.flac=00;36:*.m4a=00;36:*.mid=00;36:*.midi=00;36:*.mka=00;36:*.mp3=00;36:*.mpc=00;36:*.ogg=00;36:*.ra=00;36:*.wav=00;36:*.oga=00;36:*.opus=00;36:*.spx=00;36:*.xspf=00;36:\
*~=00;90:*#=00;90:*.bak=00;90:*.crdownload=00;90:*.dpkg-dist=00;90:*.dpkg-new=00;90:*.dpkg-old=00;90:*.dpkg-tmp=00;90:*.old=00;90:*.orig=00;90:*.part=00;90:*.rej=00;90:*.rpmnew=00;90:*.rpmorig=00;90:*.rpmsave=00;90:*.swp=00;90:*.tmp=00;90:*.ucf-dist=00;90:*.ucf-new=00;90:*.ucf-old=00;90";

/// What the names of files are colored by: by what they are (`di`, `ln`,
/// `ex`…) and by the ends of their names (`*.png`).
#[derive(Clone, Debug, Default)]
pub struct Colors {
    /// The codes of each kind of file, as written.
    kinds: HashMap<String, String>,
    /// The ends of names and their looks.
    suffixes: Vec<(String, Sgr)>,
}

/// Whether codes color: not none, nor `0` (`00`).
fn colors(codes: &str) -> bool {
    !matches!(codes.trim(), "" | "0" | "00")
}

impl Colors {
    /// As `$LS_COLORS` says, or, without it, GNU's database.
    pub fn from_env() -> Colors {
        match std::env::var("LS_COLORS") {
            Ok(s) if !s.trim().is_empty() => Colors::parse(&s),
            _ => Colors::parse(DEFAULT),
        }
    }

    /// Colors as written in `$LS_COLORS`: `key=codes` separated by `:`.
    pub fn parse(s: &str) -> Colors {
        let mut c = Colors::default();
        for (key, codes) in s.split(':').filter_map(|kv| kv.split_once('=')) {
            match key.strip_prefix('*') {
                Some(suffix) => c.suffixes.push((suffix.to_string(), Sgr::parse(codes))),
                None => {
                    c.kinds.insert(key.to_string(), codes.to_string());
                }
            }
        }
        c
    }

    /// The codes of a kind of file, when they color.
    fn kind(&self, key: &str) -> Option<&str> {
        self.kinds.get(key).map(String::as_str).filter(|c| colors(c))
    }

    /// The look of a kind of file (none, when it is not colored).
    fn look(&self, key: &str) -> Sgr {
        self.kind(key).map(Sgr::parse).unwrap_or_default()
    }

    /// The look of a file of a mode named `name`, as `ls` classifies it: a
    /// regular file set-user-ID, set-group-ID, anyone can run or with
    /// several names, or else by the end of its name; a directory sticky
    /// and writable by others, writable by others or sticky.
    fn of(&self, mode: u32, nlink: u64, name: &str) -> Sgr {
        let key = match Kind::of_mode(mode) {
            Kind::File => match () {
                _ if mode & 0o4000 != 0 && self.kind("su").is_some() => "su",
                _ if mode & 0o2000 != 0 && self.kind("sg").is_some() => "sg",
                _ if mode & 0o111 != 0 && self.kind("ex").is_some() => "ex",
                _ if nlink > 1 && self.kind("mh").is_some() => "mh",
                _ => return self.suffix(name).unwrap_or_else(|| self.look("fi")),
            },
            Kind::Dir => match () {
                _ if mode & 0o1002 == 0o1002 && self.kind("tw").is_some() => "tw",
                _ if mode & 0o002 != 0 && self.kind("ow").is_some() => "ow",
                _ if mode & 0o1000 != 0 && self.kind("st").is_some() => "st",
                _ => "di",
            },
            Kind::Link => "ln",
            Kind::Fifo => "pi",
            Kind::Socket => "so",
            Kind::Block => "bd",
            Kind::Char => "cd",
        };
        self.look(key)
    }

    /// The look of a file by the end of its name: the longest end given
    /// that it has (the same capitals first, then any).
    fn suffix(&self, name: &str) -> Option<Sgr> {
        let exact = self.suffixes.iter().filter(|(s, _)| name.ends_with(s.as_str())).max_by_key(|(s, _)| s.len());
        let lower = name.to_lowercase();
        exact.or_else(|| self.suffixes.iter().filter(|(s, _)| lower.ends_with(&s.to_lowercase())).max_by_key(|(s, _)| s.len())).map(|(_, l)| *l)
    }

    /// The look of the name of an entry. A link is `ln` (`ln=target`: as
    /// what it points to), or `or` when broken.
    pub fn name(&self, e: &Entry) -> Sgr {
        let Some(link) = &e.link else { return self.of(e.mode, e.nlink, &e.name) };
        let as_target = self.kinds.get("ln").is_some_and(|c| c == "target");
        match link.mode {
            Some(m) if as_target => self.of(m, 1, &e.name),
            None if as_target || self.kind("or").is_some() => self.look("or"),
            _ if as_target => Sgr::default(),
            _ => self.look("ln"),
        }
    }

    /// The look of what a link points to, as `ls -l` writes it after its
    /// name: as what it is, or `mi` when it is missing (`or`, without `mi`).
    pub fn target(&self, e: &Entry) -> Sgr {
        let Some(link) = &e.link else { return Sgr::default() };
        match link.mode {
            Some(m) => self.of(m, 1, &link.target),
            None if self.kind("mi").is_some() => self.look("mi"),
            None => self.look("or"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn entry(name: &str, mode: u32, link: Option<Option<u32>>) -> Entry {
        Entry {
            path: PathBuf::from(name),
            name: name.into(),
            kind: Kind::of_mode(mode),
            mode,
            nlink: 1,
            size: 0,
            modified: None,
            entries: None,
            link: link.map(|mode| crate::listing::Link { target: "x.tar.gz".into(), mode }),
        }
    }

    #[test]
    fn codes_say_how_text_shows() {
        let bold_blue = Sgr { fg: Some(Color::Ansi(4)), bold: true, ..Sgr::default() };
        assert_eq!(Sgr::parse("01;34"), bold_blue);
        assert_eq!(Sgr::parse("30;42"), Sgr { fg: Some(Color::Ansi(0)), bg: Some(Color::Ansi(2)), ..Sgr::default() });
        assert_eq!(Sgr::parse("00;90").fg, Some(Color::Ansi(8)));
        assert_eq!(Sgr::parse("38;5;208;48;2;1;2;3;4"), Sgr {
            fg: Some(Color::Indexed(208)),
            bg: Some(Color::Rgb(1, 2, 3)),
            underline: true,
            ..Sgr::default()
        });
        assert_eq!(Sgr::parse("01;03;07;09;0"), Sgr::default());
    }

    #[test]
    fn names_are_colored_as_ls_colors_them() {
        let c = Colors::parse(DEFAULT);
        let blue = Sgr::parse("01;34");
        assert_eq!(c.name(&entry("src", 0o040755, None)), blue);
        // Directories writable by others, sticky or not.
        assert_eq!(c.name(&entry("tmp", 0o041777, None)), Sgr::parse("30;42"));
        assert_eq!(c.name(&entry("pub", 0o040777, None)), Sgr::parse("34;42"));
        assert_eq!(c.name(&entry("run.sh", 0o100755, None)), Sgr::parse("01;32"));
        assert_eq!(c.name(&entry("passwd", 0o104755, None)), Sgr::parse("37;41"));
        assert_eq!(c.name(&entry("a.txt", 0o100644, None)), Sgr::default());
        // By the end of the name, capitals or not; a file anyone can run is not.
        assert_eq!(c.name(&entry("cat.PNG", 0o100644, None)), Sgr::parse("01;35"));
        assert_eq!(c.name(&entry("x.tar.gz", 0o100644, None)), Sgr::parse("01;31"));
        assert_eq!(c.name(&entry("notes~", 0o100644, None)), Sgr::parse("00;90"));
        assert_eq!(c.name(&entry("cat.png", 0o100755, None)), Sgr::parse("01;32"));
        assert_eq!(c.name(&entry("pipe", 0o010644, None)), Sgr::parse("40;33"));
        // A link, and what it points to; broken, `or` (no `mi` by default).
        let link = entry("l", 0o120777, Some(Some(0o100644)));
        assert_eq!((c.name(&link), c.target(&link)), (Sgr::parse("01;36"), Sgr::parse("01;31")));
        let broken = entry("l", 0o120777, Some(None));
        assert_eq!((c.name(&broken), c.target(&broken)), (Sgr::parse("40;31;01"), Sgr::parse("40;31;01")));
        // As `$LS_COLORS` says: links as what they point to, `mi` given.
        let c = Colors::parse("di=1;33:ln=target:mi=05;37;41:*.gz=4");
        assert_eq!(c.name(&entry("l.gz", 0o120777, Some(Some(0o100644)))), Sgr::parse("4"));
        assert_eq!(c.name(&link), Sgr::default());
        assert_eq!(c.target(&broken), Sgr::parse("37;41"));
        assert_eq!(c.name(&entry("d", 0o040755, None)), Sgr::parse("1;33"));
        assert_eq!(c.name(&entry("a.txt", 0o100755, None)), Sgr::default());
    }
}
