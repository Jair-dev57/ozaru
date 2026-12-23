//! Text: the characters of a page, put together into words and lines
//! (ISO 32000-2, section 9.10).

mod analysis;
mod bidi;
mod columns;
mod extract;
mod glyph;
mod line;
mod markdown;
mod select;
mod structure;
mod tables;
mod tags;
mod trace;
mod tree;
mod word;

pub use analysis::sensitive;
pub use analysis::{
    MatchStyle, TextMatch, TextSpan, is_bold_name, is_italic_name, page_search, page_spans,
};
pub use bidi::{BidiClass, bidi_class, bidi_levels, paragraph_level};
pub use columns::read_columns;
pub use extract::{
    PageBlocks, PageMarkdown, PageProblem, PageTables, PageText, PageWords, TextBlock,
    document_blocks, document_blocks_colored, document_markdown, document_tables, document_text,
    document_words, page_blocks, page_text, page_words,
};
pub use glyph::{TextChar, characters};
pub use line::{TextLine, lines};
pub use markdown::{MarkdownStyle, page_markdown, table_markdown};
pub use select::{text_between, text_in_rectangle};
pub use structure::{
    Heading, PageLine, PageStructure, Region, RegionKind, document_structure, page_lines,
    page_structure,
};
pub use tables::{Table, TableCell, TableStrategy, page_tables};
pub use tags::{element_text, tag_texts};
pub use trace::{PageTrace, TraceChar, TraceSpan, document_trace};
pub use tree::{TreeBlock, TreeChar, TreeLine, TreeSpan, page_tree};
pub use word::{TextWord, line_text, line_words, needs_space};
