//! Plain text with ranges that style it, link it, put something in it or give it structure,
//! turned into paragraphs of runs.
//!
//! WordPress.com sends some text, such as a notification's, as plain text plus ranges over it.
//! Ranges can nest, overlap and cover no text, and they count positions in UTF-16 units. This
//! module resolves them into [`StyledParagraph`]s. A paragraph says what makes it a heading, a
//! quote or a list item. Its text comes as [`StyledTextRun`]s, each with its own styles.
//!
//! To build attributed text, start each paragraph on a new line, styled and indented by what the
//! paragraph says. Then append each of its runs: the run's attachment, or else its text, with the
//! run's styles and link.

use crate::{
    comments::CommentId,
    posts::PostId,
    wp_com::{WpComSiteId, me::WpComUserId},
};
use std::collections::{HashMap, HashSet};

/// A paragraph to show: body text, a heading, preformatted text or a separator, maybe inside
/// quotes or list items.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StyledParagraph {
    pub kind: StyledParagraphKind,
    /// How many quotes the paragraph is inside. 0 when it isn't quoted.
    pub quote_depth: u32,
    /// How many list items the paragraph is inside: 1 in an item of a list, 2 in an item of a
    /// list inside an item, and 0 outside any list. Indent it by this many levels.
    pub list_depth: u32,
    /// The bullet or number to show before the paragraph. Only an item's first paragraph has
    /// one. A later paragraph of the same item is indented without one.
    pub marker: Option<StyledListMarker>,
    /// The paragraph's text, in order. A separator has none, and neither does the paragraph of a
    /// list item with nothing to show, which is there for its marker.
    pub runs: Vec<StyledTextRun>,
}

/// What a paragraph is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum StyledParagraphKind {
    /// A paragraph of text.
    Body,
    /// A heading, from 1 (the largest) to 6.
    Heading { level: u8 },
    /// Text whose spaces and line breaks are kept, usually in a fixed-width font.
    Preformatted,
    /// A line across the text, between two parts of it. It has no runs.
    Separator,
}

/// What to show before a list item's first paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum StyledListMarker {
    /// A bullet, for an item of a bulleted list or an item outside any list.
    Bullet,
    /// The item's place in a numbered list, from 1.
    Number { number: u32 },
}

/// A piece of a paragraph's text with one set of styles, at most one link, and maybe something to
/// show in its place.
///
/// A run with an `attachment` shows the attachment instead of its `text`, which is then a
/// description of it, such as an image's alternative text, and is often empty.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StyledTextRun {
    /// The run's part of the text.
    pub text: String,
    /// The run's styles, outermost first, each at most once.
    pub styles: Vec<TextRunStyle>,
    /// Where the run leads, when it's a link. A run inside two links leads where the inner one
    /// does.
    pub link: Option<TextRunLink>,
    /// Something to show instead of the run's text.
    pub attachment: Option<TextRunAttachment>,
}

/// How a run looks.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum TextRunStyle {
    Bold,
    Italic,
    Strikethrough,
    Superscript,
    Subscript,
    /// Code, in a fixed-width font.
    Code,
    /// The title of a work, usually in italics.
    Citation,
    /// Text to highlight, such as the words that matched a search.
    Highlight,
    /// Text to show as a button. Its run usually has a link.
    Button,
}

/// Where a run leads.
///
/// The person, site, post and comment links have the thing's IDs, for an app to open it itself,
/// and its web address. Each is there only when the API sent it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TextRunLink {
    /// A web address.
    Web { url: String },
    /// A person.
    User {
        user_id: Option<WpComUserId>,
        /// The person's site.
        site_id: Option<WpComSiteId>,
        url: Option<String>,
    },
    /// A site.
    Site {
        site_id: Option<WpComSiteId>,
        url: Option<String>,
    },
    /// A post or a page.
    Post {
        site_id: Option<WpComSiteId>,
        post_id: Option<PostId>,
        url: Option<String>,
    },
    /// A comment.
    Comment {
        site_id: Option<WpComSiteId>,
        post_id: Option<PostId>,
        comment_id: Option<CommentId>,
        url: Option<String>,
    },
}

/// Something a run shows instead of its text.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TextRunAttachment {
    /// An image. The run's text, when it has any, is the image's alternative text.
    Image {
        url: String,
        /// In pixels, when the API sent a number of pixels.
        width: Option<u32>,
        /// In pixels, when the API sent a number of pixels.
        height: Option<u32>,
        /// An emoji drawn as an image: show it at the size of the text around it.
        is_emoji: bool,
        /// A badge, such as an achievement's.
        is_badge: bool,
    },
    /// An icon: a character in the Noticons font.
    Icon { character: String },
    /// A line break inside the paragraph.
    LineBreak,
}

/// What a range does to the text it covers.
#[derive(Debug, Clone, Default)]
pub(crate) struct TextMark {
    /// From the start up to, but not including, the end, in UTF-16 units, as sent.
    pub indices: (u32, u32),
    pub style: Option<TextRunStyle>,
    pub link: Option<TextRunLink>,
    /// Something to show instead of the text the mark covers. A `\n` right before or after a
    /// [`TextRunAttachment::LineBreak`] that covers no text shows nothing of its own, except in
    /// preformatted text.
    pub attachment: Option<TextRunAttachment>,
    pub block: Option<TextBlock>,
    /// The range's ID, which only means something inside the same text. IDs that are numbers are in
    /// document order: a range's is lower than those of the ranges inside it and after it.
    pub id: Option<String>,
    /// The [`Self::id`] of the range this one is inside.
    pub parent: Option<String>,
}

impl TextMark {
    /// The number in the mark's own ID, when it is one.
    fn number(&self) -> Option<u64> {
        self.id.as_deref().and_then(|id| id.parse().ok())
    }

    /// The key that sorts marks into document order, from the numbers in their IDs. A mark without
    /// one comes right after its parent, or first when its parent has none either.
    fn document_order(&self) -> Option<(u64, bool)> {
        let parent = || self.parent.as_deref().and_then(|id| id.parse().ok());
        self.number()
            .map(|id| (id, false))
            .or_else(|| parent().map(|parent| (parent, true)))
    }
}

/// What a mark makes of the paragraphs it covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextBlock {
    /// Plain paragraphs, such as an HTML `<p>` or `<div>`. It starts and ends paragraphs without
    /// changing how they look.
    Paragraph,
    Heading(u8),
    Preformatted,
    Quote,
    /// A list whose items are the [`Self::ListItem`] marks inside it.
    List(ListKind),
    /// An item of the first list in its chain of parents, or else of the smallest list around it.
    ListItem,
    /// A separator at the mark's position. It covers no text.
    Separator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListKind {
    Numbered,
    Bulleted,
}

/// Where each character of a text starts, in UTF-16 units and in bytes.
struct Utf16Index {
    /// One entry per character, then one for the end of the text.
    starts: Vec<(u32, usize)>,
    /// Where each `\n` is, in UTF-16 units.
    newlines: Vec<u32>,
}

impl Utf16Index {
    fn new(text: &str) -> Self {
        let mut starts = Vec::with_capacity(text.len() + 1);
        let mut newlines = Vec::new();
        let mut utf16 = 0u32;
        for (byte, character) in text.char_indices() {
            starts.push((utf16, byte));
            if character == '\n' {
                newlines.push(utf16);
            }
            utf16 += character.len_utf16() as u32;
        }
        starts.push((utf16, text.len()));
        Self { starts, newlines }
    }

    fn len(&self) -> u32 {
        self.starts.last().map_or(0, |(utf16, _)| *utf16)
    }

    /// The start of the character that `position` is in.
    fn floor(&self, position: u32) -> u32 {
        match self
            .starts
            .binary_search_by_key(&position, |(utf16, _)| *utf16)
        {
            Ok(_) => position,
            Err(next) => self.starts[next - 1].0,
        }
    }

    /// The end of the character that `position` is in.
    fn ceil(&self, position: u32) -> u32 {
        match self
            .starts
            .binary_search_by_key(&position, |(utf16, _)| *utf16)
        {
            Ok(_) => position,
            Err(next) => self.starts[next].0,
        }
    }

    /// The byte offset of `position`, which is at the start of a character or the end of the
    /// text.
    fn byte(&self, position: u32) -> usize {
        let found = self
            .starts
            .binary_search_by_key(&position, |(utf16, _)| *utf16)
            .expect("positions are at the start of a character");
        self.starts[found].1
    }
}

/// A mark with a position that fits the text.
struct Placed {
    start: u32,
    end: u32,
    /// Its place in the list of marks, which is in document order and breaks ties.
    order: usize,
}

impl Placed {
    fn len(&self) -> u32 {
        self.end - self.start
    }

    fn covers(&self, start: u32, end: u32) -> bool {
        self.start <= start && end <= self.end
    }
}

/// Resolves `marks` over `text` into paragraphs. A block mark below is one with a
/// [`TextMark::block`].
///
/// A `\n` inside preformatted text becomes a line break. Elsewhere, a `\n` right before or after a
/// line break mark shows nothing, as in HTML, and any other `\n` ends a paragraph. Each is left out
/// of the runs, except inside the text an attachment covers, where it stays and ends no paragraph.
/// Block marks also start and end paragraphs, except inside an attachment. A paragraph with only
/// spaces and line breaks in it, such as the indentation between two blocks, is left out. A list
/// item with nothing to show, including one that covers no text, still gets one paragraph, with no
/// runs, for its marker.
///
/// An attachment that covers no text is in the first block in its chain of parents, or in no block.
/// Blocks can start and end at its position, and separators and other attachments can be there too.
/// So its block and the document order of the marks decide which paragraph it goes in:
///
/// - At the end of a block with text, it goes at the end of the block's last paragraph with text.
/// - Anywhere else, it goes with the text right after it, or else the text right before it. Text of
///   another block doesn't count, even when that block is inside the attachment's block.
/// - In both cases, text on the other side of a separator, or of a block that covers no text,
///   doesn't count.
/// - With no such text, as for an image before its figure's caption or in a block with no text, it
///   gets a paragraph of its own.
///
/// Positions that don't fit the text never fail. A mark that ends before it starts covers no text
/// at its start. One past the end of the text is moved to the end. A mark with a position between
/// the two halves of a character is widened to the whole character, or moved to the start of the
/// character when it covers no text.
pub(crate) fn styled_paragraphs(text: &str, marks: &[TextMark]) -> Vec<StyledParagraph> {
    let index = Utf16Index::new(text);
    let length = index.len();
    let mut marks = marks.to_vec();
    marks.sort_by_key(TextMark::document_order);
    let mut placed: Vec<Placed> = marks
        .iter()
        .enumerate()
        .map(|(order, mark)| {
            let (start, end) = mark.indices;
            let end = end.max(start);
            let (start, end) = if start > length {
                (length, length)
            } else {
                (start, end.min(length))
            };
            let is_empty = start == end;
            let start = index.floor(start);
            let end = if is_empty { start } else { index.ceil(end) };
            Placed { start, end, order }
        })
        .collect();

    let line_breaks: HashSet<u32> = placed
        .iter()
        .filter(|placed| {
            placed.len() == 0
                && marks[placed.order].attachment == Some(TextRunAttachment::LineBreak)
        })
        .map(|placed| placed.start)
        .collect();
    let is_preformatted = |position: u32| {
        placed.iter().any(|placed| {
            marks[placed.order].block == Some(TextBlock::Preformatted)
                && placed.covers(position, position + 1)
        })
    };
    let (preformatted_newlines, other_newlines): (Vec<u32>, Vec<u32>) = index
        .newlines
        .iter()
        .copied()
        .partition(|newline| is_preformatted(*newline));
    let (line_break_newlines, paragraph_breaks): (Vec<u32>, Vec<u32>) = other_newlines
        .into_iter()
        .partition(|newline| line_breaks.contains(newline) || line_breaks.contains(&(newline + 1)));
    // The marks after this many are the line breaks added here.
    let sent_count = marks.len();
    for newline in &preformatted_newlines {
        placed.push(Placed {
            start: *newline,
            end: *newline,
            order: marks.len(),
        });
        marks.push(TextMark {
            indices: (*newline, *newline),
            attachment: Some(TextRunAttachment::LineBreak),
            ..Default::default()
        });
    }
    // The `\n`s inside paragraphs, which runs leave out.
    let left_out: HashSet<u32> = line_break_newlines
        .into_iter()
        .chain(preformatted_newlines)
        .collect();

    // Attachments over text can't be split. Where they overlap, the one that starts first wins,
    // and the longer one where they start together.
    let mut covering_attachments: Vec<&Placed> = placed
        .iter()
        .filter(|placed| marks[placed.order].attachment.is_some() && placed.len() > 0)
        .collect();
    covering_attachments
        .sort_by_key(|placed| (placed.start, u32::MAX - placed.len(), placed.order));
    let mut attachment_spans: Vec<&Placed> = Vec::new();
    for attachment in covering_attachments {
        if attachment_spans
            .last()
            .is_none_or(|last| attachment.start >= last.end)
        {
            attachment_spans.push(attachment);
        }
    }
    let inside_attachment = |position: u32| {
        attachment_spans
            .iter()
            .find(|span| span.start < position && position < span.end)
    };

    let mut splits = vec![0, length];
    for placed in &placed {
        match marks[placed.order].block {
            Some(TextBlock::Separator) => splits.push(placed.start),
            Some(_) => splits.extend([placed.start, placed.end]),
            None => {}
        }
    }
    splits.extend(
        paragraph_breaks
            .iter()
            .flat_map(|newline| [*newline, newline + 1]),
    );
    // A paragraph doesn't end inside an attachment, which can't be split.
    splits.retain(|position| inside_attachment(*position).is_none());
    splits.sort_unstable();
    splits.dedup();
    let paragraph_breaks: HashSet<u32> = paragraph_breaks.into_iter().collect();
    let mut spans: Vec<Span> = splits
        .windows(2)
        .filter(|window| !(window[1] - window[0] == 1 && paragraph_breaks.contains(&window[0])))
        .map(|window| Span {
            start: window[0],
            end: window[1],
            owner: None,
            follows: None,
        })
        .collect();

    let styling: Vec<&Placed> = placed
        .iter()
        .filter(|placed| {
            let mark = &marks[placed.order];
            mark.style.is_some() || mark.link.is_some()
        })
        .collect();

    // Points: attachments that cover no text, such as an icon or a line break.
    let mut points: Vec<(u32, &Placed)> = placed
        .iter()
        .filter(|placed| marks[placed.order].attachment.is_some() && placed.len() == 0)
        .map(|placed| {
            let position = inside_attachment(placed.start).map_or(placed.start, |span| span.start);
            (position, placed)
        })
        .collect();
    points.sort_by_key(|(position, placed)| (*position, placed.order));
    let ids = marks_by_id(&marks, &placed);
    let blocks: Vec<&Placed> = placed
        .iter()
        .filter(|placed| {
            marks[placed.order]
                .block
                .is_some_and(|block| block != TextBlock::Separator)
        })
        .collect();
    // A list item with no span of text in it, such as one that covers no text, gets an empty
    // span of its own at its start, so its marker has a paragraph.
    let empty_items: Vec<Span> = placed
        .iter()
        .filter(|item| {
            marks[item.order].block == Some(TextBlock::ListItem)
                && !spans.iter().any(|span| item.covers(span.start, span.end))
        })
        .map(|item| Span {
            start: item.start,
            end: item.start,
            owner: Some(item.order),
            follows: None,
        })
        .collect();

    // Separators, and blocks that cover no text. They keep a point at their position apart from
    // what's on their other side.
    let empty_blocks: Vec<&Placed> = placed
        .iter()
        .filter(|placed| marks[placed.order].block.is_some() && placed.len() == 0)
        .collect();
    // The span each point goes in: one with text, or an empty one.
    let point_span = |position: u32, point: &Placed| {
        let its_block = parent_block(&marks, &ids, point.order);
        let empty_blocks_here = || {
            empty_blocks
                .iter()
                .filter(|block| block.start == position)
                .map(|block| block.order)
        };
        let follows = empty_blocks_here()
            .filter(|block| *block < point.order)
            .max();
        let is_before_an_empty_block = empty_blocks_here().any(|block| block > point.order);
        let empty_span = Span {
            start: position,
            end: position,
            owner: its_block,
            follows,
        };
        // The line break of a `\n` in preformatted text has no parent to say which block it's in.
        // It goes where the `\n` is.
        if point.order >= sent_count {
            return span_of(&spans, position).unwrap_or(empty_span);
        }
        let its_block_covers =
            |span: &Span| its_block.is_none_or(|block| placed[block].covers(span.start, span.end));
        // At the end of its block, a point goes in the block's last span, though the next
        // paragraph starts there too.
        if follows.is_none() && its_block.is_some_and(|block| placed[block].end == position) {
            return spans
                .iter()
                .rfind(|span| its_block_covers(span))
                .copied()
                .unwrap_or(empty_span);
        }
        // Whether the point's block is the innermost one around the span. For a point in no block,
        // whether no block is around the span.
        let is_in_its_block = |span: &Span| {
            its_block_covers(span)
                && blocks
                    .iter()
                    .filter(|block| block.covers(span.start, span.end))
                    .all(|block| {
                        its_block.is_some_and(|its_block| {
                            block.order == its_block
                                || is_inside(&marks, &ids, its_block, block.order)
                        })
                    })
        };
        let around = |span: &&Span| span.start < position && position < span.end;
        let after = |span: &&Span| {
            span.start == position && !is_before_an_empty_block && is_in_its_block(span)
        };
        let before =
            |span: &&Span| span.end == position && follows.is_none() && is_in_its_block(span);
        spans
            .iter()
            .find(around)
            .or_else(|| spans.iter().find(after))
            .or_else(|| spans.iter().find(before))
            .copied()
            .unwrap_or(empty_span)
    };
    let point_spans: Vec<Span> = points
        .iter()
        .map(|(position, point)| point_span(*position, point))
        .collect();
    spans.extend(empty_items);
    spans.extend(&point_spans);
    spans.sort_unstable();
    spans.dedup();

    let markers = list_item_markers(&marks, &ids, &blocks);

    // The points in each span, with their positions.
    let mut points_by_span: HashMap<Span, Vec<(u32, &Placed)>> = HashMap::new();
    for ((position, point), span) in points.iter().zip(point_spans) {
        // A block's last span can end before the block does, at a `\n` that ends a paragraph. The
        // point then goes at the span's end.
        let position = (*position).clamp(span.start, span.end);
        points_by_span
            .entry(span)
            .or_default()
            .push((position, *point));
    }

    // Each paragraph with where it goes, and the list item it's the start of, if any. Paragraphs
    // that cover no text go before the text at their position, in document order.
    let mut paragraphs: Vec<((u32, usize), StyledParagraph, Option<usize>)> = Vec::new();
    for span in &spans {
        let Span {
            start, end, owner, ..
        } = *span;
        let span_points = points_by_span.get(span).map_or(&[][..], Vec::as_slice);
        let runs = span_runs(SpanRuns {
            text,
            index: &index,
            marks: &marks,
            ids: &ids,
            styling: &styling,
            attachment_spans: &attachment_spans,
            left_out: &left_out,
            points: span_points,
            start,
            end,
        });
        let covering: Vec<&Placed> = if start < end {
            blocks
                .iter()
                .copied()
                .filter(|block| block.covers(start, end))
                .collect()
        } else {
            // An empty span is inside the blocks strictly around its position, its owner, and the
            // blocks the owner names as its parents. A block that only starts or ends at the
            // position doesn't count.
            blocks
                .iter()
                .copied()
                .filter(|block| {
                    (block.start < start && start < block.end)
                        || owner.is_some_and(|owner| {
                            owner == block.order || is_inside(&marks, &ids, owner, block.order)
                        })
                })
                .collect()
        };
        let innermost = |wanted: fn(TextBlock) -> bool| {
            covering
                .iter()
                .filter(|block| marks[block.order].block.is_some_and(wanted))
                .min_by_key(|block| (block.len(), usize::MAX - block.order))
        };
        let kind = match innermost(|block| matches!(block, TextBlock::Heading(_)))
            .and_then(|heading| marks[heading.order].block)
        {
            Some(TextBlock::Heading(level)) => StyledParagraphKind::Heading { level },
            _ if innermost(|block| block == TextBlock::Preformatted).is_some() => {
                StyledParagraphKind::Preformatted
            }
            _ => StyledParagraphKind::Body,
        };
        // The innermost item is the one no other item around the paragraph names as a parent.
        // Items can cover the same text, so their size can't tell.
        let items: Vec<&Placed> = covering
            .iter()
            .copied()
            .filter(|block| marks[block.order].block == Some(TextBlock::ListItem))
            .collect();
        let item = items
            .iter()
            .filter(|outer| {
                !items.iter().any(|inner| {
                    inner.order != outer.order && is_inside(&marks, &ids, inner.order, outer.order)
                })
            })
            .min_by_key(|item| (item.len(), usize::MAX - item.order))
            .map(|item| item.order);
        let order = if start < end {
            usize::MAX
        } else {
            span_points
                .first()
                .map(|(_, point)| point.order)
                .or(owner)
                .unwrap_or_default()
        };
        paragraphs.push((
            (start, order),
            StyledParagraph {
                kind,
                quote_depth: count(&covering, &marks, TextBlock::Quote),
                list_depth: count(&covering, &marks, TextBlock::ListItem),
                marker: None,
                runs,
            },
            item,
        ));
    }
    for separator in placed
        .iter()
        .filter(|placed| marks[placed.order].block == Some(TextBlock::Separator))
    {
        // A separator covers no text, so a block that starts or ends at its position is around
        // it only when it's the separator's parent, or a parent of its parent.
        let at = separator.start;
        let covering: Vec<&Placed> = blocks
            .iter()
            .copied()
            .filter(|block| {
                (block.start < at && at < block.end)
                    || is_inside(&marks, &ids, separator.order, block.order)
            })
            .collect();
        paragraphs.push((
            (separator.start, separator.order),
            StyledParagraph {
                kind: StyledParagraphKind::Separator,
                quote_depth: count(&covering, &marks, TextBlock::Quote),
                list_depth: count(&covering, &marks, TextBlock::ListItem),
                marker: None,
                runs: Vec::new(),
            },
            None,
        ));
    }
    paragraphs.sort_by_key(|(at, _, _)| *at);

    let shows_something = |paragraph: &StyledParagraph| {
        paragraph.kind == StyledParagraphKind::Separator
            || paragraph.runs.iter().any(|run| match &run.attachment {
                Some(TextRunAttachment::LineBreak) => false,
                Some(_) => true,
                None => !run.text.trim().is_empty(),
            })
    };
    let items_shown: HashSet<usize> = paragraphs
        .iter()
        .filter(|(_, paragraph, _)| shows_something(paragraph))
        .filter_map(|(_, _, item)| *item)
        .collect();
    let mut marked_items: HashSet<usize> = HashSet::new();
    paragraphs
        .into_iter()
        .filter_map(|(_, mut paragraph, item)| {
            if !shows_something(&paragraph) {
                // A list item with nothing to show keeps its first paragraph, empty, for its
                // marker.
                item.filter(|item| !items_shown.contains(item) && !marked_items.contains(item))?;
                paragraph.runs.clear();
            }
            if let Some(item) = item
                && marked_items.insert(item)
            {
                paragraph.marker = markers.get(&item).copied();
            }
            Some(paragraph)
        })
        .collect()
}

/// A stretch of the text that's one paragraph, or an empty one that's a paragraph of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Span {
    start: u32,
    end: u32,
    /// The block this empty span is for, by its place in the list of marks: a list item with no
    /// text, or the block an attachment is in. A span with text has none, and neither does the span
    /// of an attachment in no block.
    owner: Option<usize>,
    /// For an attachment's empty span, the last separator or block with no text that comes before
    /// the attachment at the same position.
    follows: Option<usize>,
}

/// The span with text for `position`: the one that starts there, else the one around it, else the
/// one that ends there.
fn span_of(spans: &[Span], position: u32) -> Option<Span> {
    spans
        .iter()
        .find(|span| span.start == position)
        .or_else(|| {
            spans
                .iter()
                .find(|span| span.start < position && position < span.end)
        })
        .or_else(|| spans.iter().find(|span| span.end == position))
        .copied()
}

fn count(covering: &[&Placed], marks: &[TextMark], block: TextBlock) -> u32 {
    covering
        .iter()
        .filter(|placed| marks[placed.order].block == Some(block))
        .count() as u32
}

/// What [`span_runs`] needs to build the runs of one paragraph's span of the text.
struct SpanRuns<'a> {
    text: &'a str,
    index: &'a Utf16Index,
    marks: &'a [TextMark],
    ids: &'a HashMap<&'a str, usize>,
    styling: &'a [&'a Placed],
    attachment_spans: &'a [&'a Placed],
    /// The `\n`s inside paragraphs, which runs leave out.
    left_out: &'a HashSet<u32>,
    /// The attachments that cover no text in this span, with their positions, in order.
    points: &'a [(u32, &'a Placed)],
    start: u32,
    end: u32,
}

fn span_runs(
    SpanRuns {
        text,
        index,
        marks,
        ids,
        styling,
        attachment_spans,
        left_out,
        points,
        start,
        end,
    }: SpanRuns,
) -> Vec<StyledTextRun> {
    let inside_attachment = |position: u32| {
        attachment_spans
            .iter()
            .any(|span| span.start < position && position < span.end)
    };
    let mut boundaries = vec![start, end];
    for placed in styling.iter().chain(attachment_spans.iter()) {
        boundaries.extend(
            [placed.start, placed.end]
                .into_iter()
                .filter(|position| start < *position && *position < end),
        );
    }
    for newline in left_out
        .iter()
        .filter(|newline| start <= **newline && **newline < end)
    {
        boundaries.extend([*newline, newline + 1]);
    }
    boundaries
        .retain(|position| *position == start || *position == end || !inside_attachment(*position));
    boundaries.extend(points.iter().map(|(position, _)| *position));
    boundaries.sort_unstable();
    boundaries.dedup();

    let mut points = points.iter().copied().peekable();
    let mut runs: Vec<StyledTextRun> = Vec::new();
    let mut push_points_at = |position: u32, runs: &mut Vec<StyledTextRun>| {
        while let Some((_, point)) = points.next_if(|(at, _)| *at <= position) {
            let mark = &marks[point.order];
            // A mark that only touches the point's position, or covers no text, is around the point
            // when it's in the point's chain of parents.
            let covering: Vec<&Placed> = styling
                .iter()
                .copied()
                .filter(|placed| {
                    (placed.start < position && position < placed.end)
                        || ((placed.start == position
                            || placed.end == position
                            || placed.len() == 0)
                            && is_inside(marks, ids, point.order, placed.order))
                })
                .collect();
            let (styles, link) = styles_and_link(&covering, marks);
            runs.push(StyledTextRun {
                text: String::new(),
                styles,
                link,
                attachment: mark.attachment.clone(),
            });
        }
    };

    for window in boundaries.windows(2) {
        let (from, to) = (window[0], window[1]);
        push_points_at(from, &mut runs);
        if to - from == 1 && left_out.contains(&from) {
            continue;
        }
        let attachment = attachment_spans
            .iter()
            .find(|span| span.start == from && span.end == to)
            .and_then(|span| marks[span.order].attachment.clone());
        let covering: Vec<&Placed> = styling
            .iter()
            .copied()
            .filter(|placed| placed.covers(from, to))
            .collect();
        let (styles, link) = styles_and_link(&covering, marks);
        let text = &text[index.byte(from)..index.byte(to)];
        match runs.last_mut() {
            Some(last)
                if attachment.is_none()
                    && last.attachment.is_none()
                    && last.styles == styles
                    && last.link == link =>
            {
                last.text.push_str(text);
            }
            _ => runs.push(StyledTextRun {
                text: text.to_string(),
                styles,
                link,
                attachment,
            }),
        }
    }
    push_points_at(end, &mut runs);
    runs
}

/// The styles of the marks over a run, outermost first, and the link of the innermost one with
/// a link.
fn styles_and_link(
    covering: &[&Placed],
    marks: &[TextMark],
) -> (Vec<TextRunStyle>, Option<TextRunLink>) {
    let mut outermost_first = covering.to_vec();
    outermost_first.sort_by_key(|placed| (u32::MAX - placed.len(), placed.order));
    let mut styles: Vec<TextRunStyle> = Vec::new();
    let mut link = None;
    for placed in outermost_first {
        let mark = &marks[placed.order];
        if let Some(style) = &mark.style
            && !styles.contains(style)
        {
            styles.push(style.clone());
        }
        if let Some(inner) = &mark.link {
            link = Some(inner.clone());
        }
    }
    (styles, link)
}

/// Each ID with the mark it belongs to, by its place in the list of marks.
///
/// A link can come without its number: the API sends the ID of the post or person it links to, or
/// of its HTML element, in its place. The marks inside the link still name the number as their
/// parent, so no mark has that ID. It then belongs to the innermost mark around them that has no
/// number and isn't a block or an attachment.
///
/// Two such links with the same parent can be at the same position, with nothing to say which one
/// an image is in. The ID then belongs to their parent, so the image stays in its block but has no
/// link.
fn marks_by_id<'a>(marks: &'a [TextMark], placed: &[Placed]) -> HashMap<&'a str, usize> {
    let mut ids: HashMap<&str, usize> = marks
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(order, mark)| mark.id.as_deref().map(|id| (id, order)))
        .collect();
    for (inner, mark) in placed.iter().zip(marks) {
        let Some(missing) = mark.parent.as_deref().filter(|id| !ids.contains_key(id)) else {
            continue;
        };
        let around: Vec<&Placed> = placed
            .iter()
            .filter(|outer| {
                let mark = &marks[outer.order];
                mark.number().is_none()
                    && mark.block.is_none()
                    && mark.attachment.is_none()
                    && outer.order < inner.order
                    && outer.covers(inner.start, inner.end)
            })
            .collect();
        // One that covers no text is there for what's inside it. One with text can be a neighbour
        // that only starts or ends there.
        let empty: Vec<&Placed> = around.iter().copied().filter(|m| m.len() == 0).collect();
        let around = if empty.is_empty() { around } else { empty };
        // The innermost ones have the latest parent. When there are several, use that parent.
        let latest = around.iter().map(|m| marks[m.order].document_order()).max();
        let innermost: Vec<&Placed> = around
            .into_iter()
            .filter(|m| Some(marks[m.order].document_order()) == latest)
            .collect();
        let found = match innermost[..] {
            [] => None,
            [only] => Some(only.order),
            [first, ..] => marks[first.order]
                .parent
                .as_deref()
                .and_then(|parent| ids.get(parent).copied()),
        };
        if let Some(found) = found {
            ids.insert(missing, found);
        }
    }
    ids
}

/// Whether the mark at `inner` names the one at `outer` as its parent, or a parent of its
/// parent, through their IDs.
fn is_inside(marks: &[TextMark], ids: &HashMap<&str, usize>, inner: usize, outer: usize) -> bool {
    let mut current = inner;
    // A chain of parents longer than the list of marks has gone round in a circle.
    for _ in 0..marks.len() {
        let Some(parent) = marks[current].parent.as_deref().and_then(|id| ids.get(id)) else {
            return false;
        };
        if *parent == outer {
            return true;
        }
        current = *parent;
    }
    false
}

/// The first list in the chain of parents of the mark at `inner`, by its place in the list of
/// marks.
fn parent_list(marks: &[TextMark], ids: &HashMap<&str, usize>, inner: usize) -> Option<usize> {
    first_parent(marks, ids, inner, |block| {
        matches!(block, TextBlock::List(_))
    })
}

/// The first block in the chain of parents of the mark at `inner`, by its place in the list of
/// marks.
fn parent_block(marks: &[TextMark], ids: &HashMap<&str, usize>, inner: usize) -> Option<usize> {
    first_parent(marks, ids, inner, |block| block != TextBlock::Separator)
}

/// The first block in the chain of parents of the mark at `inner` that `wanted` accepts, by its
/// place in the list of marks.
fn first_parent(
    marks: &[TextMark],
    ids: &HashMap<&str, usize>,
    inner: usize,
    wanted: fn(TextBlock) -> bool,
) -> Option<usize> {
    let mut current = inner;
    // A chain of parents longer than the list of marks has gone round in a circle.
    for _ in 0..marks.len() {
        let parent = *marks[current]
            .parent
            .as_deref()
            .and_then(|id| ids.get(id))?;
        if marks[parent].block.is_some_and(wanted) {
            return Some(parent);
        }
        current = parent;
    }
    None
}

/// The marker of each list item, by its place in the list of marks. An item belongs to the
/// first list in its chain of parents. Without one, it belongs to the smallest list around it.
/// It's numbered among that list's items when the list is numbered.
fn list_item_markers(
    marks: &[TextMark],
    ids: &HashMap<&str, usize>,
    blocks: &[&Placed],
) -> HashMap<usize, StyledListMarker> {
    let lists: Vec<(&Placed, ListKind)> = blocks
        .iter()
        .filter_map(|placed| match marks[placed.order].block {
            Some(TextBlock::List(kind)) => Some((*placed, kind)),
            _ => None,
        })
        .collect();
    let mut items: Vec<&Placed> = blocks
        .iter()
        .copied()
        .filter(|placed| marks[placed.order].block == Some(TextBlock::ListItem))
        .collect();
    // An item that covers no text comes before the next one, though both start at its position.
    items.sort_by_key(|placed| (placed.start, placed.end, placed.order));

    let mut counts: HashMap<usize, u32> = HashMap::new();
    items
        .into_iter()
        .map(|item| {
            let list = parent_list(marks, ids, item.order)
                .and_then(|order| lists.iter().find(|(list, _)| list.order == order))
                .or_else(|| {
                    lists
                        .iter()
                        .filter(|(list, _)| list.covers(item.start, item.end))
                        .min_by_key(|(list, _)| (list.len(), usize::MAX - list.order))
                });
            let marker = match list {
                Some((list, ListKind::Numbered)) => {
                    let count = counts.entry(list.order).or_default();
                    *count += 1;
                    StyledListMarker::Number { number: *count }
                }
                _ => StyledListMarker::Bullet,
            };
            (item.order, marker)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use TextRunStyle::{Bold, Code, Italic};

    fn style(start: u32, end: u32, style: TextRunStyle) -> TextMark {
        TextMark {
            indices: (start, end),
            style: Some(style),
            ..Default::default()
        }
    }

    fn web(start: u32, end: u32, url: &str) -> TextMark {
        TextMark {
            indices: (start, end),
            link: Some(TextRunLink::Web {
                url: url.to_string(),
            }),
            ..Default::default()
        }
    }

    fn attachment(start: u32, end: u32, attachment: TextRunAttachment) -> TextMark {
        TextMark {
            indices: (start, end),
            attachment: Some(attachment),
            ..Default::default()
        }
    }

    fn block(start: u32, end: u32, block: TextBlock) -> TextMark {
        TextMark {
            indices: (start, end),
            block: Some(block),
            ..Default::default()
        }
    }

    fn icon(character: &str) -> TextRunAttachment {
        TextRunAttachment::Icon {
            character: character.to_string(),
        }
    }

    /// The runs of text with only inline marks, which is one paragraph.
    fn runs(text: &str, marks: &[TextMark]) -> Vec<StyledTextRun> {
        let mut paragraphs = styled_paragraphs(text, marks);
        assert_eq!(
            paragraphs.len(),
            1,
            "Expected one paragraph: {paragraphs:?}"
        );
        let paragraph = paragraphs.remove(0);
        assert_eq!(paragraph.kind, StyledParagraphKind::Body);
        paragraph.runs
    }

    /// Each run as its text and styles.
    fn texts_and_styles(text: &str, marks: &[TextMark]) -> Vec<(String, Vec<TextRunStyle>)> {
        runs(text, marks)
            .into_iter()
            .map(|run| (run.text, run.styles))
            .collect()
    }

    fn owned(runs: &[(&str, &[TextRunStyle])]) -> Vec<(String, Vec<TextRunStyle>)> {
        runs.iter()
            .map(|(text, styles)| (text.to_string(), styles.to_vec()))
            .collect()
    }

    /// A paragraph's text, with a line break as `⏎`, an icon as its character, and an image as
    /// `[image]`.
    fn shown(paragraph: &StyledParagraph) -> String {
        paragraph
            .runs
            .iter()
            .map(|run| match &run.attachment {
                Some(TextRunAttachment::LineBreak) => "⏎".to_string(),
                Some(TextRunAttachment::Icon { character }) => character.clone(),
                Some(TextRunAttachment::Image { .. }) => "[image]".to_string(),
                None => run.text.clone(),
            })
            .collect()
    }

    /// Each paragraph as its text, its kind, its quote and list depths, and its marker.
    fn summary(
        text: &str,
        marks: &[TextMark],
    ) -> Vec<(
        String,
        StyledParagraphKind,
        u32,
        u32,
        Option<StyledListMarker>,
    )> {
        styled_paragraphs(text, marks)
            .iter()
            .map(|paragraph| {
                (
                    shown(paragraph),
                    paragraph.kind,
                    paragraph.quote_depth,
                    paragraph.list_depth,
                    paragraph.marker,
                )
            })
            .collect()
    }

    fn body(
        text: &str,
    ) -> (
        String,
        StyledParagraphKind,
        u32,
        u32,
        Option<StyledListMarker>,
    ) {
        (text.to_string(), StyledParagraphKind::Body, 0, 0, None)
    }

    fn item(
        text: &str,
        depth: u32,
        marker: Option<StyledListMarker>,
    ) -> (
        String,
        StyledParagraphKind,
        u32,
        u32,
        Option<StyledListMarker>,
    ) {
        (
            text.to_string(),
            StyledParagraphKind::Body,
            0,
            depth,
            marker,
        )
    }

    const BULLET: Option<StyledListMarker> = Some(StyledListMarker::Bullet);

    fn number(number: u32) -> Option<StyledListMarker> {
        Some(StyledListMarker::Number { number })
    }

    #[test]
    fn test_text_without_ranges_is_one_paragraph_of_one_run() {
        assert_eq!(
            styled_paragraphs("Hello there", &[]),
            [StyledParagraph {
                kind: StyledParagraphKind::Body,
                quote_depth: 0,
                list_depth: 0,
                marker: None,
                runs: vec![StyledTextRun {
                    text: "Hello there".to_string(),
                    styles: vec![],
                    link: None,
                    attachment: None,
                }],
            }]
        );
    }

    #[test]
    fn test_empty_text_has_no_paragraphs() {
        assert!(styled_paragraphs("", &[]).is_empty());
    }

    #[test]
    fn test_nested_ranges_are_flattened_outermost_first() {
        // "a bold and italic end": bold over "bold and italic", italic over "italic".
        let text = "a bold and italic end";
        let marks = [style(2, 17, Bold), style(11, 17, Italic)];
        assert_eq!(
            texts_and_styles(text, &marks),
            owned(&[
                ("a ", &[]),
                ("bold and ", &[Bold]),
                ("italic", &[Bold, Italic]),
                (" end", &[]),
            ])
        );
    }

    #[test]
    fn test_overlap_that_is_not_nesting_styles_both_parts() {
        let marks = [style(0, 6, Bold), style(3, 9, Italic)];
        assert_eq!(
            texts_and_styles("abcdefghij", &marks),
            owned(&[
                ("abc", &[Bold]),
                ("def", &[Bold, Italic]),
                ("ghi", &[Italic]),
                ("j", &[]),
            ])
        );
    }

    #[test]
    fn test_the_same_style_twice_shows_once() {
        let marks = [style(0, 4, Bold), style(1, 3, Bold)];
        assert_eq!(
            texts_and_styles("abcd", &marks),
            owned(&[("abcd", &[Bold])])
        );
    }

    #[test]
    fn test_empty_ranges_without_attachments_change_nothing() {
        let marks = [style(2, 2, Bold), web(0, 0, "https://example.com")];
        assert_eq!(texts_and_styles("abcd", &marks), owned(&[("abcd", &[])]));
    }

    #[test]
    fn test_a_range_past_the_end_is_cut_at_the_end() {
        assert_eq!(
            texts_and_styles("abcd", &[style(2, 9, Bold)]),
            owned(&[("ab", &[]), ("cd", &[Bold])])
        );
    }

    #[test]
    fn test_a_range_that_starts_past_the_end_covers_nothing() {
        let marks = [style(7, 9, Bold), attachment(6, 6, icon("x"))];
        let runs = runs("abcd", &marks);
        let [text, icon_run] = &runs[..] else {
            panic!("Expected the text, then the icon at its end: {runs:?}");
        };
        assert_eq!(text.text, "abcd");
        assert!(text.styles.is_empty());
        assert_eq!(icon_run.attachment, Some(icon("x")));
    }

    #[test]
    fn test_a_reversed_range_covers_nothing_at_its_start() {
        let marks = [style(3, 1, Bold), attachment(3, 1, icon("x"))];
        let runs = runs("abcd", &marks);
        let texts: Vec<_> = runs.iter().map(|run| run.text.as_str()).collect();
        assert_eq!(texts, ["abc", "", "d"]);
        assert_eq!(runs[1].attachment, Some(icon("x")));
        assert!(runs.iter().all(|run| run.styles.is_empty()));
    }

    #[test]
    fn test_positions_count_utf16_units() {
        // "😀" and "𝄞" each take two UTF-16 units, "é" one.
        let text = "😀 café 𝄞 end";
        let marks = [style(3, 7, Bold), style(8, 10, Italic)];
        assert_eq!(
            texts_and_styles(text, &marks),
            owned(&[
                ("😀 ", &[]),
                ("café", &[Bold]),
                (" ", &[]),
                ("𝄞", &[Italic]),
                (" end", &[]),
            ])
        );
    }

    #[test]
    fn test_a_position_inside_a_character_widens_to_the_whole_character() {
        // Both ends of the range fall between the halves of an emoji.
        assert_eq!(
            texts_and_styles("a😀b😀c", &[style(2, 5, Bold)]),
            owned(&[("a", &[]), ("😀b😀", &[Bold]), ("c", &[])])
        );
    }

    #[test]
    fn test_an_empty_range_inside_a_character_moves_to_its_start() {
        let runs = runs("a😀b", &[attachment(2, 2, icon("x"))]);
        let texts: Vec<_> = runs.iter().map(|run| run.text.as_str()).collect();
        assert_eq!(texts, ["a", "", "😀b"]);
    }

    #[test]
    fn test_an_attachment_covering_text_is_one_run() {
        // An image replaces its alternative text, and a style inside it doesn't split it.
        let image = TextRunAttachment::Image {
            url: "https://example.com/a.png".to_string(),
            width: Some(10),
            height: None,
            is_emoji: false,
            is_badge: false,
        };
        let marks = [
            style(0, 9, Code),
            attachment(2, 6, image.clone()),
            style(3, 4, Bold),
        ];
        let runs = runs("a [alt] b", &marks);
        let summary: Vec<_> = runs
            .iter()
            .map(|run| {
                (
                    run.text.as_str(),
                    run.styles.clone(),
                    run.attachment.is_some(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("a ", vec![Code], false),
                ("[alt", vec![Code], true),
                ("] b", vec![Code], false),
            ]
        );
        assert_eq!(runs[1].attachment, Some(image));
    }

    #[test]
    fn test_overlapping_attachments_keep_the_first() {
        let marks = [
            attachment(0, 3, icon("1")),
            attachment(2, 5, icon("2")),
            attachment(3, 4, icon("3")),
        ];
        let attachments: Vec<_> = runs("abcdef", &marks)
            .into_iter()
            .map(|run| (run.text, run.attachment))
            .collect();
        assert_eq!(
            attachments,
            [
                ("abc".to_string(), Some(icon("1"))),
                ("d".to_string(), Some(icon("3"))),
                ("ef".to_string(), None)
            ]
        );
    }

    #[test]
    fn test_empty_attachments_go_before_the_text_at_their_position() {
        let marks = [
            style(0, 4, Bold),
            attachment(0, 0, icon("1")),
            attachment(2, 2, icon("2")),
            attachment(4, 4, icon("3")),
            attachment(2, 2, icon("4")),
        ];
        let summary: Vec<_> = runs("abcd", &marks)
            .into_iter()
            .map(|run| (run.text, run.styles, run.attachment))
            .collect();
        assert_eq!(
            summary,
            [
                (String::new(), vec![], Some(icon("1"))),
                ("ab".to_string(), vec![Bold], None),
                (String::new(), vec![Bold], Some(icon("2"))),
                (String::new(), vec![Bold], Some(icon("4"))),
                ("cd".to_string(), vec![Bold], None),
                (String::new(), vec![], Some(icon("3"))),
            ],
            "At the edge of a range, an empty attachment is outside it"
        );
    }

    #[test]
    fn test_an_empty_attachment_whose_parent_is_a_range_is_inside_it() {
        let link = TextMark {
            id: Some("1".to_string()),
            ..web(0, 4, "https://example.com")
        };
        let image = TextMark {
            parent: Some("1".to_string()),
            ..attachment(0, 0, icon("x"))
        };
        let runs = runs("abcd", &[link, image]);
        assert_eq!(runs[0].attachment, Some(icon("x")));
        assert_eq!(
            runs[0].link,
            Some(TextRunLink::Web {
                url: "https://example.com".to_string()
            })
        );
    }

    #[test]
    fn test_parents_that_go_round_in_a_circle_end() {
        let a = TextMark {
            id: Some("1".to_string()),
            parent: Some("2".to_string()),
            ..attachment(0, 0, icon("a"))
        };
        let b = TextMark {
            id: Some("2".to_string()),
            parent: Some("1".to_string()),
            ..attachment(0, 0, icon("b"))
        };
        let runs = runs("x", &[style(0, 1, Bold), a, b]);
        assert!(runs[0].styles.is_empty());
    }

    #[test]
    fn test_attachments_in_empty_text() {
        let attachments: Vec<_> = runs(
            "",
            &[attachment(0, 0, icon("x")), attachment(0, 3, icon("y"))],
        )
        .into_iter()
        .map(|run| run.attachment)
        .collect();
        assert_eq!(attachments, [Some(icon("x")), Some(icon("y"))]);
    }

    #[test]
    fn test_the_inner_link_wins() {
        let marks = [
            web(0, 6, "https://example.com/outer"),
            web(2, 4, "https://example.com/inner"),
        ];
        let links: Vec<_> = runs("abcdef", &marks)
            .into_iter()
            .map(|run| match run.link {
                Some(TextRunLink::Web { url }) => {
                    url.trim_start_matches("https://example.com/").to_string()
                }
                _ => "none".to_string(),
            })
            .collect();
        assert_eq!(links, ["outer", "inner", "outer"]);
    }

    #[test]
    fn test_a_newline_ends_a_paragraph_and_is_left_out() {
        assert_eq!(
            summary("one\ntwo\n\nthree", &[]),
            [body("one"), body("two"), body("three")]
        );
    }

    #[test]
    fn test_a_style_across_a_paragraph_break_styles_both_sides() {
        let paragraphs = styled_paragraphs("ab\ncd", &[style(1, 4, Bold)]);
        let runs: Vec<Vec<(String, Vec<TextRunStyle>)>> = paragraphs
            .into_iter()
            .map(|paragraph| {
                paragraph
                    .runs
                    .into_iter()
                    .map(|run| (run.text, run.styles))
                    .collect()
            })
            .collect();
        assert_eq!(
            runs,
            [
                owned(&[("a", &[]), ("b", &[Bold])]),
                owned(&[("c", &[Bold]), ("d", &[])]),
            ]
        );
    }

    #[test]
    fn test_paragraphs_with_only_spaces_are_left_out() {
        // The API's text can keep the indentation of the HTML it came from.
        let text = "\n\t\t\tquoted";
        assert_eq!(
            summary(text, &[block(4, 10, TextBlock::Quote)]),
            [("quoted".to_string(), StyledParagraphKind::Body, 1, 0, None)]
        );
    }

    /// The API can send list items with no `\n` between them, so a block range ends a paragraph
    /// on its own.
    #[test]
    fn test_list_items_without_newlines_are_paragraphs_of_their_own() {
        let text = "Go.Join.Check.";
        let marks = [
            block(0, 14, TextBlock::List(ListKind::Numbered)),
            block(0, 3, TextBlock::ListItem),
            block(3, 8, TextBlock::ListItem),
            block(8, 14, TextBlock::ListItem),
        ];
        assert_eq!(
            summary(text, &marks),
            [
                item("Go.", 1, number(1)),
                item("Join.", 1, number(2)),
                item("Check.", 1, number(3)),
            ]
        );
    }

    /// Each item of a bulleted list is a paragraph with its own bullet, though the items look
    /// the same.
    #[test]
    fn test_each_item_of_a_bulleted_list_has_a_bullet() {
        let marks = [
            block(0, 8, TextBlock::List(ListKind::Bulleted)),
            block(0, 4, TextBlock::ListItem),
            block(4, 8, TextBlock::ListItem),
        ];
        assert_eq!(
            summary("one\ntwo\n", &marks),
            [item("one", 1, BULLET), item("two", 1, BULLET)]
        );
    }

    #[test]
    fn test_a_list_inside_a_list_item_is_one_level_deeper() {
        let marks = [
            block(0, 12, TextBlock::List(ListKind::Numbered)),
            block(0, 4, TextBlock::ListItem),
            block(4, 12, TextBlock::ListItem),
            block(8, 12, TextBlock::List(ListKind::Bulleted)),
            block(8, 12, TextBlock::ListItem),
        ];
        assert_eq!(
            summary("one\ntwo\nsub\n", &marks),
            [
                item("one", 1, number(1)),
                item("two", 1, number(2)),
                item("sub", 2, BULLET),
            ]
        );
    }

    /// `<ol><li><ul><li>y</li></ul></li><li>z</li></ol>`: the first item and the list inside it
    /// cover the same text. Each item belongs to the list its parents name, so "z" is the
    /// numbered list's second item.
    #[test]
    fn test_an_item_belongs_to_the_list_it_is_in() {
        let with_id = |id: &str, mark: TextMark| TextMark {
            id: Some(id.to_string()),
            ..mark
        };
        let with_parent = |parent: &str, mark: TextMark| TextMark {
            parent: Some(parent.to_string()),
            ..mark
        };
        let marks = [
            with_id("1", block(0, 2, TextBlock::List(ListKind::Numbered))),
            with_parent("1", with_id("2", block(0, 1, TextBlock::ListItem))),
            with_parent(
                "2",
                with_id("3", block(0, 1, TextBlock::List(ListKind::Bulleted))),
            ),
            with_parent("3", block(0, 1, TextBlock::ListItem)),
            with_parent("1", block(1, 2, TextBlock::ListItem)),
        ];
        assert_eq!(
            summary("yz", &marks),
            [item("y", 2, BULLET), item("z", 1, number(2))]
        );
    }

    /// `<ol><li><ul><li>y</li></ul></li></ol>`: both lists and both items cover the same text,
    /// and the inner list and item come first. The inner item belongs to the list that's its
    /// nearest parent, and the paragraph shows the inner item's marker.
    #[test]
    fn test_an_item_belongs_to_its_nearest_list_whatever_the_order() {
        let mark = |id: &str, parent: Option<&str>, block: TextBlock| TextMark {
            indices: (0, 1),
            block: Some(block),
            id: Some(id.to_string()),
            parent: parent.map(str::to_string),
            ..Default::default()
        };
        let marks = [
            mark("3", Some("2"), TextBlock::List(ListKind::Bulleted)),
            mark("4", Some("3"), TextBlock::ListItem),
            mark("1", None, TextBlock::List(ListKind::Numbered)),
            mark("2", Some("1"), TextBlock::ListItem),
        ];
        assert_eq!(summary("y", &marks), [item("y", 2, BULLET)]);
    }

    #[test]
    fn test_only_the_first_paragraph_of_an_item_has_its_marker() {
        let text = "first\nmore\nnext\n";
        let marks = [
            block(0, 16, TextBlock::List(ListKind::Numbered)),
            block(0, 11, TextBlock::ListItem),
            block(0, 6, TextBlock::Paragraph),
            block(6, 11, TextBlock::Paragraph),
            block(11, 16, TextBlock::ListItem),
        ];
        assert_eq!(
            summary(text, &marks),
            [
                item("first", 1, number(1)),
                item("more", 1, None),
                item("next", 1, number(2)),
            ]
        );
    }

    #[test]
    fn test_a_list_item_outside_a_list_has_a_bullet() {
        assert_eq!(
            summary("one", &[block(0, 3, TextBlock::ListItem)]),
            [item("one", 1, BULLET)]
        );
    }

    /// The API sends a `br` on the `\n` it stands for, just after it, or with no `\n` in the
    /// text at all. Each is one line break inside the paragraph.
    #[test]
    fn test_a_line_break_stays_inside_its_paragraph() {
        let line_break = |at| attachment(at, at, TextRunAttachment::LineBreak);
        assert_eq!(summary("one\ntwo", &[line_break(3)]), [body("one⏎two")]);
        assert_eq!(summary("one\ntwo", &[line_break(4)]), [body("one⏎two")]);
        assert_eq!(summary("one.two", &[line_break(4)]), [body("one.⏎two")]);
    }

    /// `one\n<br>\ntwo` and `one\n<br>\n<br>two`: in HTML, a `\n` on either side of a `<br>` shows
    /// nothing, so each `<br>` is one line break and neither `\n` adds another.
    #[test]
    fn test_newlines_on_both_sides_of_a_line_break_end_no_paragraph() {
        let line_break = |at| attachment(at, at, TextRunAttachment::LineBreak);
        assert_eq!(summary("one\n\ntwo", &[line_break(4)]), [body("one⏎two")]);
        assert_eq!(
            summary("one\n\ntwo", &[line_break(4), line_break(5)]),
            [body("one⏎⏎two")]
        );
    }

    #[test]
    fn test_preformatted_text_keeps_its_line_breaks() {
        let preformatted = |text: &str| {
            [(
                text.to_string(),
                StyledParagraphKind::Preformatted,
                0,
                0,
                None,
            )]
        };
        assert_eq!(
            summary("a\n  b\nc", &[block(0, 7, TextBlock::Preformatted)]),
            preformatted("a⏎  b⏎c")
        );
        // `<pre>a<br>\nb</pre>`: the `\n` is a line break of its own.
        assert_eq!(
            summary(
                "a\nb",
                &[
                    block(0, 3, TextBlock::Preformatted),
                    attachment(1, 1, TextRunAttachment::LineBreak),
                ]
            ),
            preformatted("a⏎⏎b")
        );
    }

    #[test]
    fn test_headings_and_quotes() {
        let marks = [
            block(0, 5, TextBlock::Heading(2)),
            block(6, 12, TextBlock::Quote),
        ];
        assert_eq!(
            summary("Title\nquoted\nplain", &marks),
            [
                (
                    "Title".to_string(),
                    StyledParagraphKind::Heading { level: 2 },
                    0,
                    0,
                    None
                ),
                ("quoted".to_string(), StyledParagraphKind::Body, 1, 0, None),
                body("plain"),
            ]
        );
    }

    /// A line break at the end of a paragraph, sent as `<p>a<br></p>` and then the `\n` that
    /// ends the paragraph, stays in that paragraph.
    #[test]
    fn test_a_line_break_at_the_end_of_a_paragraph_stays_in_it() {
        let paragraph = TextMark {
            id: Some("1".to_string()),
            ..block(0, 1, TextBlock::Paragraph)
        };
        let line_break = TextMark {
            parent: Some("1".to_string()),
            ..attachment(1, 1, TextRunAttachment::LineBreak)
        };
        assert_eq!(
            summary(
                "a\nb",
                &[paragraph, line_break, block(2, 3, TextBlock::Paragraph)]
            ),
            [body("a⏎"), body("b")]
        );
    }

    /// An image at the end of a list item stays in that item, though the next item starts at
    /// the same position.
    #[test]
    fn test_an_image_at_the_end_of_a_list_item_stays_in_it() {
        let first = TextMark {
            id: Some("2".to_string()),
            ..block(0, 3, TextBlock::ListItem)
        };
        let image = TextMark {
            parent: Some("2".to_string()),
            ..attachment(3, 3, icon("x"))
        };
        let marks = [
            block(0, 6, TextBlock::List(ListKind::Bulleted)),
            first,
            image,
            block(3, 6, TextBlock::ListItem),
        ];
        assert_eq!(
            summary("onetwo", &marks),
            [item("onex", 1, BULLET), item("two", 1, BULLET)]
        );
    }

    /// `<blockquote><p>q</p><img></blockquote>` and then more text: the quote's last character is
    /// the `\n` the server adds after `</p>`, which ends the paragraph. The image still goes in
    /// the quote's last paragraph.
    #[test]
    fn test_an_image_after_a_paragraph_break_at_the_end_of_a_block_stays_in_it() {
        let quote = TextMark {
            id: Some("1".to_string()),
            ..block(0, 2, TextBlock::Quote)
        };
        let paragraph = TextMark {
            parent: Some("1".to_string()),
            ..block(0, 1, TextBlock::Paragraph)
        };
        let image = TextMark {
            parent: Some("1".to_string()),
            ..attachment(2, 2, icon("x"))
        };
        assert_eq!(
            summary("q\nafter", &[quote, paragraph, image]),
            [
                ("qx".to_string(), StyledParagraphKind::Body, 1, 0, None),
                body("after"),
            ]
        );
    }

    /// `<li><img alt=""></li>` between two items: the item and its image cover no text, at the
    /// position where the item before it ends. The image goes in the item's own paragraph.
    #[test]
    fn test_an_image_in_an_empty_list_item_is_in_its_paragraph() {
        let empty = TextMark {
            id: Some("2".to_string()),
            ..block(1, 1, TextBlock::ListItem)
        };
        let image = TextMark {
            parent: Some("2".to_string()),
            ..attachment(1, 1, icon("x"))
        };
        let marks = [
            block(0, 2, TextBlock::List(ListKind::Numbered)),
            block(0, 1, TextBlock::ListItem),
            empty,
            image,
            block(1, 2, TextBlock::ListItem),
        ];
        assert_eq!(
            summary("ab", &marks),
            [
                item("a", 1, number(1)),
                item("x", 1, number(2)),
                item("b", 1, number(3)),
            ]
        );
    }

    fn element(id: &str, parent: Option<&str>, mark: TextMark) -> TextMark {
        TextMark {
            id: Some(id.to_string()),
            parent: parent.map(str::to_string),
            ..mark
        }
    }

    /// `<figure><img><figcaption>cap</figcaption></figure>`: an image without alternative text
    /// covers no text, so its caption starts at its position. The image isn't in the caption.
    #[test]
    fn test_an_image_is_not_in_its_caption() {
        let marks = [
            element("1", None, block(0, 3, TextBlock::Paragraph)),
            element("2", Some("1"), attachment(0, 0, icon("x"))),
            element("3", Some("1"), block(0, 3, TextBlock::Paragraph)),
        ];
        assert_eq!(summary("cap", &marks), [body("x"), body("cap")]);
    }

    /// The Media & Text block: a figure with only an image, before or after the block with the
    /// text.
    #[test]
    fn test_an_image_beside_a_block_of_text_is_a_paragraph_of_its_own() {
        let text = [
            element("4", Some("1"), block(0, 3, TextBlock::Heading(2))),
            element("1", None, block(0, 3, TextBlock::Paragraph)),
        ];
        for (at, expected) in [(0, ["x", "one"]), (3, ["one", "x"])] {
            let mut marks = text.to_vec();
            marks.push(element("2", Some("1"), block(at, at, TextBlock::Paragraph)));
            marks.push(element("3", Some("2"), attachment(at, at, icon("x"))));
            let paragraphs = styled_paragraphs("one", &marks);
            assert_eq!(paragraphs.iter().map(shown).collect::<Vec<_>>(), expected);
            let image = paragraphs.iter().find(|paragraph| shown(paragraph) == "x");
            assert_eq!(
                image.map(|image| image.kind),
                Some(StyledParagraphKind::Body),
                "The image isn't in the heading"
            );
        }
    }

    /// `<p><img>hi</p>`: an image at the start of its own block's text, such as an emoji, stays
    /// in the paragraph.
    #[test]
    fn test_an_image_at_the_start_of_its_blocks_text_stays_in_it() {
        let marks = [
            element("1", None, block(0, 2, TextBlock::Paragraph)),
            element("2", Some("1"), attachment(0, 0, icon("x"))),
        ];
        assert_eq!(summary("hi", &marks), [body("xhi")]);
    }

    /// `<p>one</p><img><p>two</p>`: the image is in no block. It isn't in the paragraph that
    /// starts at its position, or in an empty list item there.
    #[test]
    fn test_an_image_outside_any_block_is_not_in_the_next_one() {
        let mut marks = vec![
            element("1", None, block(0, 3, TextBlock::Paragraph)),
            element("2", None, attachment(4, 4, icon("x"))),
            element("3", None, block(4, 7, TextBlock::Paragraph)),
        ];
        let text = "one\ntwo";
        assert_eq!(summary(text, &marks), [body("one"), body("x"), body("two")]);

        marks.push(element("4", None, block(4, 4, TextBlock::ListItem)));
        let paragraphs = summary(text, &marks);
        assert!(paragraphs.contains(&body("x")), "{paragraphs:?}");
    }

    /// `<li>one<img><ul><li>two</li></ul></li>`: the image comes after text of its own block, so
    /// it's in that text's paragraph, though the list inside the item starts at its position. The
    /// same goes for a line break.
    #[test]
    fn test_an_attachment_between_text_and_a_block_stays_with_the_text() {
        let marks = |point: TextRunAttachment| {
            [
                element("1", None, block(0, 6, TextBlock::List(ListKind::Bulleted))),
                element("2", Some("1"), block(0, 6, TextBlock::ListItem)),
                element("3", Some("2"), attachment(3, 3, point)),
                element(
                    "4",
                    Some("2"),
                    block(3, 6, TextBlock::List(ListKind::Bulleted)),
                ),
                element("5", Some("4"), block(3, 6, TextBlock::ListItem)),
            ]
        };
        assert_eq!(
            summary("onetwo", &marks(icon("x"))),
            [item("onex", 1, BULLET), item("two", 2, BULLET)]
        );
        assert_eq!(
            summary("onetwo", &marks(TextRunAttachment::LineBreak)),
            [item("one⏎", 1, BULLET), item("two", 2, BULLET)]
        );
    }

    /// `<h2>one</h2><img>`, at the end of the text or before a `\n`: the image is in no block, so it
    /// isn't in the heading that ends at its position.
    #[test]
    fn test_an_image_outside_any_block_is_not_in_the_one_before() {
        let marks = [
            element("1", None, block(0, 3, TextBlock::Heading(2))),
            element("2", None, attachment(3, 3, icon("x"))),
        ];
        let heading = (
            "one".to_string(),
            StyledParagraphKind::Heading { level: 2 },
            0,
            0,
            None,
        );
        for text in ["one", "one\n"] {
            assert_eq!(summary(text, &marks), [heading.clone(), body("x")]);
        }
    }

    /// `<div><p>one</p><img><p>two</p></div>` with no `\n` between them: the text before the image
    /// is in a block the image isn't in, so the image is a paragraph of its own.
    #[test]
    fn test_an_image_between_two_blocks_is_in_neither() {
        let marks = [
            element("1", None, block(0, 6, TextBlock::Paragraph)),
            element("2", Some("1"), block(0, 3, TextBlock::Paragraph)),
            element("3", Some("1"), attachment(3, 3, icon("x"))),
            element("4", Some("1"), block(3, 6, TextBlock::Paragraph)),
        ];
        assert_eq!(
            summary("onetwo", &marks),
            [body("one"), body("x"), body("two")]
        );
    }

    /// `one<pre>\ntwo</pre>`: a `\n` at the start of preformatted text is a line break in it.
    #[test]
    fn test_a_newline_at_the_start_of_preformatted_text_is_in_it() {
        let preformatted = (
            "⏎two".to_string(),
            StyledParagraphKind::Preformatted,
            0,
            0,
            None,
        );
        assert_eq!(
            summary("one\ntwo", &[block(3, 7, TextBlock::Preformatted)]),
            [body("one"), preformatted]
        );
    }

    /// `<p>one</p><br><p>two</p>`, with and without a `\n` after the first paragraph: the line break
    /// is in neither paragraph. On its own it shows nothing.
    #[test]
    fn test_a_line_break_between_two_blocks_is_in_neither() {
        for (text, second) in [("onetwo", 3), ("one\ntwo", 4)] {
            let marks = [
                element("1", None, block(0, 3, TextBlock::Paragraph)),
                element(
                    "2",
                    None,
                    attachment(second, second, TextRunAttachment::LineBreak),
                ),
                element("3", None, block(second, second + 3, TextBlock::Paragraph)),
            ];
            assert_eq!(summary(text, &marks), [body("one"), body("two")]);
        }
    }

    /// `<blockquote><img>\n<p>q</p></blockquote>`: the image is at the quote's start, and a `\n`
    /// ends its paragraph. It's still in the quote.
    #[test]
    fn test_an_image_before_a_newline_at_the_start_of_a_quote_is_in_the_quote() {
        let marks = [
            element("1", None, block(0, 2, TextBlock::Quote)),
            element("2", Some("1"), attachment(0, 0, icon("x"))),
            element("3", Some("1"), block(1, 2, TextBlock::Paragraph)),
        ];
        let quoted = |text: &str| (text.to_string(), StyledParagraphKind::Body, 1, 0, None);
        assert_eq!(summary("\nq", &marks), [quoted("x"), quoted("q")]);
    }

    /// `<img><img>` and `<img><div><img></div><img><p>one</p>`, with the marks in reverse: images at
    /// the same position are in the order of their IDs, which are numbers. "10" comes after "9".
    #[test]
    fn test_images_at_the_same_position_are_in_document_order() {
        let marks = [
            element("10", None, attachment(0, 0, icon("y"))),
            element("9", None, attachment(0, 0, icon("x"))),
        ];
        assert_eq!(summary("", &marks), [body("xy")]);

        let marks = [
            element("13", None, block(0, 3, TextBlock::Paragraph)),
            element("12", None, attachment(0, 0, icon("z"))),
            element("11", Some("10"), attachment(0, 0, icon("y"))),
            element("10", None, block(0, 0, TextBlock::Paragraph)),
            element("9", None, attachment(0, 0, icon("x"))),
        ];
        assert_eq!(
            summary("one", &marks),
            [body("x"), body("y"), body("z"), body("one")]
        );
    }

    /// `one<hr><img>` and `<img><hr>one`: an image stays on its side of a separator at its
    /// position, instead of going with the text on the other side. In `<img><hr><img>`, each image
    /// stays on its own side.
    #[test]
    fn test_an_image_stays_on_its_side_of_a_separator() {
        let separator = || (String::new(), StyledParagraphKind::Separator, 0, 0, None);
        let marks = |at: u32, image: &str, line: &str| {
            [
                element(image, None, attachment(at, at, icon("x"))),
                element(line, None, block(at, at, TextBlock::Separator)),
            ]
        };
        assert_eq!(
            summary("one", &marks(3, "2", "1")),
            [body("one"), separator(), body("x")]
        );
        assert_eq!(
            summary("one", &marks(0, "1", "2")),
            [body("x"), separator(), body("one")]
        );
        let [first, line] = marks(0, "1", "2");
        let second = element("3", None, attachment(0, 0, icon("y")));
        assert_eq!(
            summary("", &[first, line, second]),
            [body("x"), separator(), body("y")]
        );
    }

    /// `<li>one<a><img></a></li>` with a link whose ID isn't the one its image names: the image is
    /// in the link and the item. When another such link ends there, as in
    /// `<li><a>one</a><a><img></a></li>`, the one that covers no text is the image's.
    #[test]
    fn test_an_image_in_a_link_without_its_own_id_is_in_it() {
        let link = |id: Option<&str>, start: u32| TextMark {
            id: id.map(str::to_string),
            parent: Some("1".to_string()),
            ..web(start, 3, "https://example.com")
        };
        let list_item = || element("1", None, block(0, 3, TextBlock::ListItem));
        let image = || element("9", Some("8"), attachment(3, 3, icon("x")));
        for marks in [
            vec![list_item(), link(None, 3), image()],
            vec![list_item(), link(Some("html-id"), 3), image()],
            vec![list_item(), link(None, 0), link(None, 3), image()],
        ] {
            assert_eq!(summary("one", &marks), [item("onex", 1, BULLET)]);
            let paragraphs = styled_paragraphs("one", &marks);
            let image = paragraphs[0].runs.last().expect("the image's run");
            assert!(image.attachment.is_some() && image.link.is_some());
        }
    }

    /// `<a></a><h2><a><img></a>one</h2>` with links whose IDs aren't the ones their contents name:
    /// the image is in the link inside the heading, which is the innermost one.
    #[test]
    fn test_an_image_is_in_the_innermost_link_without_its_own_id() {
        let link = |parent: Option<&str>| TextMark {
            parent: parent.map(str::to_string),
            ..web(0, 0, "https://example.com")
        };
        let marks = [
            link(None),
            link(Some("2")),
            element("2", None, block(0, 3, TextBlock::Heading(2))),
            element("4", Some("3"), attachment(0, 0, icon("x"))),
        ];
        let heading = StyledParagraphKind::Heading { level: 2 };
        assert_eq!(
            summary("one", &marks),
            [("xone".to_string(), heading, 0, 0, None)]
        );
    }

    /// `<blockquote><a><img></a><a><img></a></blockquote>` with links whose IDs aren't the ones
    /// their images name: nothing says which image is in which link. The images are still in the
    /// quote.
    #[test]
    fn test_images_in_links_that_cant_be_told_apart_stay_in_their_block() {
        let link = || TextMark {
            parent: Some("1".to_string()),
            ..web(0, 0, "https://example.com")
        };
        let marks = [
            element("1", None, block(0, 0, TextBlock::Quote)),
            link(),
            link(),
            element("3", Some("2"), attachment(0, 0, icon("x"))),
            element("5", Some("4"), attachment(0, 0, icon("y"))),
        ];
        assert_eq!(
            summary("", &marks),
            [("xy".to_string(), StyledParagraphKind::Body, 1, 0, None)]
        );
    }

    /// `a<a href><img></a>b`: a link around only an image without alternative text covers no
    /// text either. The image is still a link, and the text beside it isn't.
    #[test]
    fn test_a_link_that_covers_only_an_image_links_it() {
        let marks = [
            element("1", None, web(1, 1, "https://example.com")),
            element("2", Some("1"), attachment(1, 1, icon("x"))),
        ];
        let linked: Vec<_> = runs("ab", &marks)
            .into_iter()
            .map(|run| (run.text, run.link.is_some()))
            .collect();
        assert_eq!(
            linked,
            [
                ("a".to_string(), false),
                (String::new(), true),
                ("b".to_string(), false)
            ]
        );

        // `<blockquote><p>q</p><a href><img></a></blockquote>`: the image goes in the quote's last
        // paragraph, which ends before the link's position. It's still a link there.
        let marks = [
            element("1", None, block(0, 2, TextBlock::Quote)),
            element("2", Some("1"), block(0, 1, TextBlock::Paragraph)),
            element("3", Some("1"), web(2, 2, "https://example.com")),
            element("4", Some("3"), attachment(2, 2, icon("x"))),
        ];
        let paragraphs = styled_paragraphs("q\nafter", &marks);
        assert_eq!(shown(&paragraphs[0]), "qx");
        assert!(paragraphs[0].runs[1].link.is_some());
    }

    /// An attachment over text with a `\n` in it isn't split into two paragraphs.
    #[test]
    fn test_a_paragraph_doesnt_end_inside_an_attachment() {
        assert_eq!(
            summary("ab\ncd", &[attachment(1, 4, icon("x"))]),
            [body("axd")]
        );
    }

    /// `<li></li><li></li>` between two items: two items cover no text at the same position.
    /// Each gets a paragraph of its own.
    #[test]
    fn test_two_empty_list_items_in_a_row_each_keep_their_marker() {
        let marks = [
            block(0, 2, TextBlock::List(ListKind::Numbered)),
            block(0, 1, TextBlock::ListItem),
            block(1, 1, TextBlock::ListItem),
            block(1, 1, TextBlock::ListItem),
            block(1, 2, TextBlock::ListItem),
        ];
        assert_eq!(
            summary("ab", &marks),
            [
                item("a", 1, number(1)),
                item("", 1, number(2)),
                item("", 1, number(3)),
                item("b", 1, number(4)),
            ]
        );
    }

    /// `<li><p><img alt=""></p></li>`: the image names the paragraph as its parent, and the item
    /// covers only the `\n` the server adds after `</p>`. The image goes in the item's paragraph.
    #[test]
    fn test_an_image_in_a_paragraph_of_an_empty_list_item_is_in_its_paragraph() {
        let item_mark = TextMark {
            id: Some("2".to_string()),
            ..block(1, 2, TextBlock::ListItem)
        };
        let paragraph = TextMark {
            id: Some("3".to_string()),
            parent: Some("2".to_string()),
            ..block(1, 1, TextBlock::Paragraph)
        };
        let image = TextMark {
            parent: Some("3".to_string()),
            ..attachment(1, 1, icon("x"))
        };
        let marks = [
            block(0, 3, TextBlock::List(ListKind::Numbered)),
            block(0, 1, TextBlock::ListItem),
            item_mark,
            paragraph,
            image,
            block(2, 3, TextBlock::ListItem),
        ];
        assert_eq!(
            summary("a\nb", &marks),
            [
                item("a", 1, number(1)),
                item("x", 1, number(2)),
                item("b", 1, number(3)),
            ]
        );
    }

    /// A list item with nothing to show keeps an empty paragraph with its marker, as a browser
    /// shows its number on an empty line: one of only spaces, one with only a line break, and
    /// one that covers no text.
    #[test]
    fn test_a_list_item_with_nothing_to_show_keeps_its_marker() {
        let list = block(0, 3, TextBlock::List(ListKind::Numbered));
        let only_spaces = [
            list.clone(),
            block(0, 1, TextBlock::ListItem),
            block(1, 2, TextBlock::ListItem),
            block(2, 3, TextBlock::ListItem),
        ];
        let expected = [
            item("a", 1, number(1)),
            item("", 1, number(2)),
            item("b", 1, number(3)),
        ];
        assert_eq!(summary("a b", &only_spaces), expected);

        let empty = TextMark {
            id: Some("2".to_string()),
            ..block(1, 1, TextBlock::ListItem)
        };
        let line_break = TextMark {
            parent: Some("2".to_string()),
            ..attachment(1, 1, TextRunAttachment::LineBreak)
        };
        let list = block(0, 2, TextBlock::List(ListKind::Numbered));
        let with_line_break = [
            list.clone(),
            block(0, 1, TextBlock::ListItem),
            empty.clone(),
            line_break,
            block(1, 2, TextBlock::ListItem),
        ];
        assert_eq!(summary("ab", &with_line_break), expected);

        let covering_no_text = [
            list,
            block(0, 1, TextBlock::ListItem),
            empty,
            block(1, 2, TextBlock::ListItem),
        ];
        assert_eq!(summary("ab", &covering_no_text), expected);

        // `<li><p></p></li>`: the item covers only the `\n` the server adds after `</p>`.
        let only_a_paragraph_break = [
            block(0, 3, TextBlock::List(ListKind::Numbered)),
            block(0, 1, TextBlock::ListItem),
            block(1, 2, TextBlock::ListItem),
            block(1, 1, TextBlock::Paragraph),
            block(2, 3, TextBlock::ListItem),
        ];
        assert_eq!(summary("a\nb", &only_a_paragraph_break), expected);
    }

    /// A paragraph of only line breaks, sent as `<p><br></p>`, is left out like one of only
    /// spaces.
    #[test]
    fn test_a_paragraph_of_only_line_breaks_is_left_out() {
        let line_break = attachment(2, 2, TextRunAttachment::LineBreak);
        assert_eq!(
            summary(
                "a\n\nb",
                &[
                    block(0, 1, TextBlock::Paragraph),
                    block(2, 2, TextBlock::Paragraph),
                    line_break,
                    block(3, 4, TextBlock::Paragraph)
                ]
            ),
            [body("a"), body("b")]
        );
    }

    /// A separator right after a quote, at the position where the quote ends, isn't in it.
    #[test]
    fn test_a_separator_after_a_quote_is_outside_it() {
        let marks = [
            block(0, 2, TextBlock::Quote),
            block(2, 2, TextBlock::Separator),
        ];
        assert_eq!(
            summary("q\nafter", &marks),
            [
                ("q".to_string(), StyledParagraphKind::Body, 1, 0, None),
                (String::new(), StyledParagraphKind::Separator, 0, 0, None),
                body("after"),
            ]
        );
    }

    /// A separator at the start of a quote is in it when it names the quote as its parent.
    #[test]
    fn test_a_separator_names_the_block_it_is_in() {
        let quote = TextMark {
            id: Some("1".to_string()),
            ..block(0, 5, TextBlock::Quote)
        };
        let separator = TextMark {
            parent: Some("1".to_string()),
            ..block(0, 0, TextBlock::Separator)
        };
        assert_eq!(
            summary("quote", &[quote, separator]),
            [
                (String::new(), StyledParagraphKind::Separator, 1, 0, None),
                ("quote".to_string(), StyledParagraphKind::Body, 1, 0, None),
            ]
        );
    }

    #[test]
    fn test_a_separator_is_a_paragraph_between_the_text_around_it() {
        assert_eq!(
            summary("above\nbelow", &[block(6, 6, TextBlock::Separator)]),
            [
                body("above"),
                (String::new(), StyledParagraphKind::Separator, 0, 0, None),
                body("below"),
            ]
        );
    }
}
