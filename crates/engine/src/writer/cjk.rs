//! The fonts of the Asian scripts every reader has: Chinese (simplified and
//! traditional), Japanese and Korean (ISO 32000-2, section 9.7.5).
//!
//! The font isn't in the file. The PDF names it and the reader draws the
//! characters with a font of its own for that script, so a file with Asian text
//! stays small. Each character is two bytes, its Unicode value (UCS-2), which a
//! predefined CMap turns into the number of its glyph in the Adobe character
//! collection of the script.

use super::Editor;
use super::canvas::text_width;
use crate::base::{Error, ErrorKind, Result};
use crate::fonts::StandardFont;
use crate::syntax::{Dictionary, Name, Object, PdfString, StringFormat};

/// A script whose font every reader has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CjkFont {
    /// Simplified Chinese (`Adobe-GB1`).
    SimplifiedChinese,
    /// Traditional Chinese (`Adobe-CNS1`).
    TraditionalChinese,
    /// Japanese (`Adobe-Japan1`).
    Japanese,
    /// Korean (`Adobe-Korea1`).
    Korean,
}

impl CjkFont {
    /// The font a name stands for: `china-s` (simplified Chinese), `china-t`
    /// (traditional Chinese), `japan` and `korea`, in any case, with the other
    /// spellings people use.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().replace([' ', '_'], "-").as_str() {
            "china-s" | "china-ss" | "chinese-simplified" | "zh-cn" | "gb" => {
                Some(Self::SimplifiedChinese)
            }
            "china-t" | "china-ts" | "chinese-traditional" | "zh-tw" | "big5" => {
                Some(Self::TraditionalChinese)
            }
            "japan" | "japan-s" | "japanese" | "ja" => Some(Self::Japanese),
            "korea" | "korea-s" | "korean" | "ko" => Some(Self::Korean),
            _ => None,
        }
    }

    /// The name PDF files give the font.
    pub fn name(self) -> &'static str {
        match self {
            Self::SimplifiedChinese => "STSong-Light",
            Self::TraditionalChinese => "MSung-Light",
            Self::Japanese => "HeiseiMin-W3",
            Self::Korean => "HYSMyeongJo-Medium",
        }
    }

    /// The CMap that turns the Unicode of a character into a glyph.
    pub fn cmap(self) -> &'static str {
        match self {
            Self::SimplifiedChinese => "UniGB-UCS2-H",
            Self::TraditionalChinese => "UniCNS-UCS2-H",
            Self::Japanese => "UniJIS-UCS2-H",
            Self::Korean => "UniKS-UCS2-H",
        }
    }

    // The Adobe character collection: its ordering and last supplement.
    fn collection(self) -> (&'static str, i64) {
        match self {
            Self::SimplifiedChinese => ("GB1", 5),
            Self::TraditionalChinese => ("CNS1", 7),
            Self::Japanese => ("Japan1", 6),
            Self::Korean => ("Korea1", 2),
        }
    }

    /// How wide `character` is, in thousandths of the text size: the ASCII
    /// characters have the widths of Helvetica, which the file gives to the
    /// first glyphs of the collection (they are Latin in all four), and every
    /// other character is a whole em.
    pub fn advance(character: char) -> f64 {
        match character as u32 {
            0x20..=0x7E => {
                text_width(StandardFont::Helvetica, 1000.0, &character.to_string()).unwrap_or(500.0)
            }
            _ => 1000.0,
        }
    }

    /// The width of `text` at `size` points. It is an `UnsupportedCharacter`
    /// error for a character outside the Basic Multilingual Plane, which a
    /// two-byte code can't hold, and for a control character.
    pub fn text_width(self, size: f64, text: &str) -> Result<f64> {
        let mut total = 0.0;
        for character in text.chars() {
            Self::check(character)?;
            total += Self::advance(character);
        }
        Ok(total * size / 1000.0)
    }

    fn check(character: char) -> Result<()> {
        if (character as u32) > 0xFFFF || character.is_control() {
            return Err(Error::new(ErrorKind::UnsupportedCharacter, 0));
        }
        Ok(())
    }

    /// The bytes of `text` as the font writes them: two for each character.
    pub fn encode(self, text: &str) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(text.len() * 2);
        for character in text.chars() {
            Self::check(character)?;
            bytes.extend_from_slice(&(character as u16).to_be_bytes());
        }
        Ok(bytes)
    }

    /// Adds the objects of the font to `editor` and returns the dictionary
    /// of the font to put in a page's resources.
    pub(crate) fn embed(self, editor: &mut Editor<'_, '_>) -> Dictionary {
        let (ordering, supplement) = self.collection();
        let mut system = Dictionary::new();
        system.insert(
            Name::from("Registry"),
            Object::String(PdfString::new(b"Adobe".to_vec(), StringFormat::Literal)),
        );
        system.insert(
            Name::from("Ordering"),
            Object::String(PdfString::new(
                ordering.as_bytes().to_vec(),
                StringFormat::Literal,
            )),
        );
        system.insert(Name::from("Supplement"), Object::Integer(supplement));

        // A font that isn't in the file still says what it looks like.
        let mut descriptor = Dictionary::new();
        descriptor.insert(
            Name::from("Type"),
            Object::Name(Name::from("FontDescriptor")),
        );
        descriptor.insert(
            Name::from("FontName"),
            Object::Name(Name::from(self.name())),
        );
        descriptor.insert(Name::from("Flags"), Object::Integer(6));
        descriptor.insert(
            Name::from("FontBBox"),
            Object::Array(
                [-25, -254, 1000, 880]
                    .into_iter()
                    .map(Object::Integer)
                    .collect(),
            ),
        );
        descriptor.insert(Name::from("ItalicAngle"), Object::Integer(0));
        descriptor.insert(Name::from("Ascent"), Object::Integer(880));
        descriptor.insert(Name::from("Descent"), Object::Integer(-120));
        descriptor.insert(Name::from("CapHeight"), Object::Integer(880));
        descriptor.insert(Name::from("StemV"), Object::Integer(80));
        let descriptor = editor.add(Object::Dictionary(descriptor));

        let mut descendant = Dictionary::new();
        descendant.insert(Name::from("Type"), Object::Name(Name::from("Font")));
        descendant.insert(
            Name::from("Subtype"),
            Object::Name(Name::from("CIDFontType0")),
        );
        descendant.insert(
            Name::from("BaseFont"),
            Object::Name(Name::from(self.name())),
        );
        descendant.insert(Name::from("CIDSystemInfo"), Object::Dictionary(system));
        descendant.insert(Name::from("FontDescriptor"), Object::Reference(descriptor));
        // Whole-em characters, and the widths of Helvetica for the Latin glyphs
        // that come first in every collection: CIDs 1 to 95 are the ASCII
        // characters from the space on.
        descendant.insert(Name::from("DW"), Object::Integer(1000));
        let latin: Vec<Object> = (0x20..=0x7E_u8)
            .map(|code| Object::Integer(Self::advance(char::from(code)).round() as i64))
            .collect();
        descendant.insert(
            Name::from("W"),
            Object::Array(vec![Object::Integer(1), Object::Array(latin)]),
        );
        let descendant = editor.add(Object::Dictionary(descendant));

        // The codes are Unicode, so what extracts is the code itself.
        let to_unicode = editor.add_stream(Dictionary::new(), IDENTITY_TO_UNICODE.to_vec());

        let mut font = Dictionary::new();
        font.insert(Name::from("Type"), Object::Name(Name::from("Font")));
        font.insert(Name::from("Subtype"), Object::Name(Name::from("Type0")));
        font.insert(
            Name::from("BaseFont"),
            Object::Name(Name::from(self.name())),
        );
        font.insert(
            Name::from("Encoding"),
            Object::Name(Name::from(self.cmap())),
        );
        font.insert(
            Name::from("DescendantFonts"),
            Object::Array(vec![Object::Reference(descendant)]),
        );
        font.insert(Name::from("ToUnicode"), Object::Reference(to_unicode));
        font
    }
}

const IDENTITY_TO_UNICODE: &[u8] = b"/CIDInit /ProcSet findresource begin
12 dict begin
begincmap
/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def
/CMapName /Adobe-Identity-UCS def
/CMapType 2 def
1 begincodespacerange
<0000> <FFFF>
endcodespacerange
1 beginbfrange
<0000> <FFFF> <0000>
endbfrange
endcmap
CMapName currentdict /CMap defineresource pop
end
end
";
