use serde_json::{Value, json};

pub const MAX_COPIES: u32 = 999;

const fn mm(v: f32) -> f32 {
    v * 72.0 / 25.4
}

const fn inch(v: f32) -> f32 {
    v * 72.0
}

/// A choice with a stable id (used in the settings file and for the buttons) and a label: a key of
/// `locales/*.json`, or the text itself where no language changes it.
macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $id:literal, $label:literal;)* }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name { $($variant),* }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            pub fn id(self) -> &'static str {
                match self { $(Self::$variant => $id),* }
            }

            pub fn label(self) -> &'static str {
                match self { $(Self::$variant => $label),* }
            }

            fn from_id(id: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|c| c.id() == id)
            }
        }
    };
}

choices!(Paper {
    A4 = "a4", "A4";
    A3 = "a3", "A3";
    A5 = "a5", "A5";
    Letter = "letter", "print.letter";
    Legal = "legal", "print.legal";
    Photo4x6 = "4x6", "4 × 6 in";
    Photo5x7 = "5x7", "5 × 7 in";
});

impl Paper {
    /// Width and height in points, upright.
    pub fn size(self) -> (f32, f32) {
        match self {
            Self::A4 => (mm(210.0), mm(297.0)),
            Self::A3 => (mm(297.0), mm(420.0)),
            Self::A5 => (mm(148.0), mm(210.0)),
            Self::Letter => (inch(8.5), inch(11.0)),
            Self::Legal => (inch(8.5), inch(14.0)),
            Self::Photo4x6 => (inch(4.0), inch(6.0)),
            Self::Photo5x7 => (inch(5.0), inch(7.0)),
        }
    }
}

choices!(Layout {
    Full = "full", "print.full_page";
    Two = "grid-2", "print.per_page_2";
    Four = "grid-4", "print.per_page_4";
    Six = "grid-6", "print.per_page_6";
    Nine = "grid-9", "print.per_page_9";
    Photo9x13 = "photo-9x13", "9×13 cm";
    Photo10x15 = "photo-10x15", "10×15 cm";
    Photo13x18 = "photo-13x18", "13×18 cm";
    Photo20x25 = "photo-20x25", "20×25 cm";
    Wallet = "wallet", "print.wallet";
    Passport = "passport", "35×45 mm";
    ContactSheet = "contact", "print.contact_sheet";
});

/// How a layout arranges the sheet.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Arrangement {
    Full,
    Grid(u32),
    /// True-size prints of `w` x `h` points; `gap` is left between neighbours.
    Fixed { w: f32, h: f32, gap: f32 },
    Contact,
}

impl Layout {
    pub(crate) fn arrangement(self) -> Arrangement {
        let photo = |w, h| Arrangement::Fixed { w: mm(w), h: mm(h), gap: 6.0 };
        // these are cut apart, so they may touch
        let small = |w, h| Arrangement::Fixed { w, h, gap: 0.0 };
        match self {
            Self::Full => Arrangement::Full,
            Self::Two => Arrangement::Grid(2),
            Self::Four => Arrangement::Grid(4),
            Self::Six => Arrangement::Grid(6),
            Self::Nine => Arrangement::Grid(9),
            Self::Photo9x13 => photo(90.0, 130.0),
            Self::Photo10x15 => photo(100.0, 150.0),
            Self::Photo13x18 => photo(130.0, 180.0),
            Self::Photo20x25 => photo(200.0, 250.0),
            Self::Wallet => small(inch(2.5), inch(3.5)),
            Self::Passport => small(mm(35.0), mm(45.0)),
            Self::ContactSheet => Arrangement::Contact,
        }
    }
}

choices!(
    /// How the picture takes its cell. `ActualSize` is 96 pixels to the inch.
    Scaling {
        Fit = "fit", "print.fit_whole";
        Fill = "fill", "print.fill";
        ActualSize = "actual", "action.actualSize";
    }
);

choices!(Orientation {
    Auto = "auto", "print.auto";
    Portrait = "portrait", "print.portrait";
    Landscape = "landscape", "print.landscape";
});

choices!(Margins {
    None = "none", "print.margin_none";
    Narrow = "narrow", "print.margin_narrow";
    Normal = "normal", "print.margin_normal";
    Wide = "wide", "print.margin_wide";
});

impl Margins {
    /// Left free on every side, in points.
    pub fn width(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Narrow => inch(0.25),
            Self::Normal => inch(0.5),
            Self::Wide => inch(1.25),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintSettings {
    /// `None` saves a PDF.
    pub printer: Option<String>,
    pub paper: Paper,
    pub layout: Layout,
    pub scaling: Scaling,
    pub orientation: Orientation,
    pub margins: Margins,
    /// How many times the picture is printed, `1..=MAX_COPIES`.
    pub copies: u32,
    /// Which sheets, as typed; empty is all of them.
    pub sheets: String,
    pub fill_sheet: bool,
    pub grayscale: bool,
    pub auto_turn: bool,
    pub file_names: bool,
}

impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            printer: Option::None,
            paper: Paper::A4,
            layout: Layout::Full,
            scaling: Scaling::Fit,
            orientation: Orientation::Auto,
            margins: Margins::Normal,
            copies: 1,
            sheets: String::new(),
            fill_sheet: false,
            grayscale: false,
            auto_turn: true,
            file_names: false,
        }
    }
}

impl PrintSettings {
    /// Names are printed: asked for, or the layout is made of them.
    pub fn prints_names(&self) -> bool {
        self.file_names || self.layout == Layout::ContactSheet
    }

    pub fn to_json(&self) -> Value {
        json!({
            "printer": self.printer,
            "paper": self.paper.id(),
            "layout": self.layout.id(),
            "scaling": self.scaling.id(),
            "orientation": self.orientation.id(),
            "margins": self.margins.id(),
            "copies": self.copies,
            "sheets": self.sheets,
            "fill_sheet": self.fill_sheet,
            "grayscale": self.grayscale,
            "auto_turn": self.auto_turn,
            "file_names": self.file_names,
        })
    }

    /// Never fails: what is missing or unknown keeps its default.
    pub fn from_json(value: &Value) -> Self {
        let d = Self::default();
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        let flag = |key: &str, default: bool| value.get(key).and_then(Value::as_bool).unwrap_or(default);
        Self {
            printer: text("printer").filter(|p| !p.is_empty()).map(str::to_owned),
            paper: text("paper").and_then(Paper::from_id).unwrap_or(d.paper),
            layout: text("layout").and_then(Layout::from_id).unwrap_or(d.layout),
            scaling: text("scaling").and_then(Scaling::from_id).unwrap_or(d.scaling),
            orientation: text("orientation").and_then(Orientation::from_id).unwrap_or(d.orientation),
            margins: text("margins").and_then(Margins::from_id).unwrap_or(d.margins),
            copies: value
                .get("copies")
                .and_then(Value::as_u64)
                .filter(|&c| (1..=u64::from(MAX_COPIES)).contains(&c))
                .map_or(d.copies, |c| c as u32),
            sheets: text("sheets").map_or(d.sheets, str::to_owned),
            fill_sheet: flag("fill_sheet", d.fill_sheet),
            grayscale: flag("grayscale", d.grayscale),
            auto_turn: flag("auto_turn", d.auto_turn),
            file_names: flag("file_names", d.file_names),
        }
    }
}
