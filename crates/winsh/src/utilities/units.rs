pub(super) enum Units {
    Blocks { bytes: u128, suffix: String },
    Human(u128),
}

impl Units {
    pub fn blocks(bytes: u128) -> Self {
        Self::Blocks {
            bytes,
            suffix: String::new(),
        }
    }

    pub fn parse(spec: &str) -> Option<Self> {
        if spec == "human-readable" {
            return Some(Self::Human(1024));
        }
        if spec == "si" {
            return Some(Self::Human(1000));
        }
        let split = spec
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(spec.len());
        let (number, unit) = spec.split_at(split);
        if spec.is_empty() {
            return None;
        }
        let (base, letter) = if let Some(s) = unit.strip_suffix("iB") {
            (1024u128, s)
        } else if let Some(s) = unit.strip_suffix('B') {
            (1000, s)
        } else {
            (1024, unit)
        };
        let power = if unit.is_empty() || unit == "B" {
            0
        } else {
            if letter.len() != 1 {
                return None;
            }
            "KMGTPEZYRQ".find(letter.to_ascii_uppercase().as_str())? as u32 + 1
        };
        let count: u128 = if number.is_empty() {
            1
        } else {
            number.parse().ok()?
        };
        let bytes = base.checked_pow(power)?.checked_mul(count)?;
        let suffix = if number.is_empty() {
            match unit {
                "KB" => "kB",
                "k" => "K",
                s => s,
            }
            .to_string()
        } else {
            String::new()
        };
        (bytes > 0).then_some(Self::Blocks { bytes, suffix })
    }

    pub fn header(&self, portable: bool) -> String {
        let Self::Blocks { bytes, .. } = self else {
            return "Size".into();
        };
        if portable {
            return format!("{bytes}-blocks");
        }
        for (base, decimal) in [(1024u128, false), (1000, true)] {
            for (i, prefix) in "KMGTPEZYRQ".char_indices().rev() {
                let scale = base.pow(i as u32 + 1);
                if bytes.is_multiple_of(scale) {
                    let unit = if decimal && i == 0 { 'k' } else { prefix };
                    return format!(
                        "{}{unit}{}-blocks",
                        bytes / scale,
                        if decimal { "B" } else { "" }
                    );
                }
            }
        }
        format!("{bytes}B-blocks")
    }

    pub fn format(&self, bytes: u128) -> String {
        match self {
            Self::Blocks {
                bytes: unit,
                suffix,
            } => format!("{}{suffix}", bytes.div_ceil(*unit)),
            Self::Human(base) => {
                let mut scale = 1;
                for suffix in ["", "K", "M", "G", "T", "P", "E", "Z", "Y", "R", "Q"] {
                    let rounded = bytes.div_ceil(scale);
                    if rounded < *base {
                        let tenths = (bytes * 10).div_ceil(scale);
                        let suffix = if *base == 1000 && suffix == "K" {
                            "k"
                        } else {
                            suffix
                        };
                        return if scale > 1 && tenths < 100 {
                            format!("{}.{}{suffix}", tenths / 10, tenths % 10)
                        } else {
                            format!("{rounded}{suffix}")
                        };
                    }
                    scale *= base;
                }
                bytes.to_string()
            }
        }
    }
}
