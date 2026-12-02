//! Lazy traversal of the compatibility body's existing semantic block order.

use crate::dom::{Block, Document};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Block,
    Heading,
    CiteText,
    Gap,
}

#[derive(Clone, Copy)]
pub(super) struct Entry<'a> {
    pub block: &'a Block,
    pub kind: Kind,
    pub level: u8,
    pub fragment: u32,
    pub styled: bool,
}

#[derive(Clone, Copy)]
enum Work<'a> {
    Entry(Entry<'a>),
    Children {
        blocks: &'a [Block],
        index: usize,
        level: u8,
        fragment: u32,
        cite: bool,
        root: bool,
        styled: bool,
    },
}

pub(super) struct Source<'a> {
    pending: Vec<Work<'a>>,
    ready: Option<Entry<'a>>,
}

impl<'a> Source<'a> {
    pub fn new(doc: &'a Document) -> Self {
        Self {
            pending: vec![Work::Children {
                blocks: &doc.body,
                index: 0,
                level: 2,
                fragment: 0,
                cite: false,
                root: true,
                styled: !doc.stylesheets.is_empty(),
            }],
            ready: None,
        }
    }

    pub fn prepare(&mut self, anchors: &mut Vec<String>) -> Option<Entry<'a>> {
        if self.ready.is_some() {
            return self.ready;
        }
        while let Some(work) = self.pending.pop() {
            let Some(entry) = self.enter(work) else {
                continue;
            };
            match (entry.kind, entry.block) {
                (_, Block::Styled { inner, .. }) if !entry.styled => {
                    self.pending.push(Work::Entry(Entry {
                        block: inner,
                        ..entry
                    }));
                }
                (Kind::Block, Block::Section(section)) => {
                    if let Some(id) = section.id.as_ref().filter(|id| !id.is_empty()) {
                        anchors.push(id.clone());
                    }
                    self.pending.push(Work::Children {
                        blocks: &section.children,
                        index: 0,
                        level: entry.level.saturating_add(1),
                        fragment: entry.fragment,
                        cite: false,
                        root: false,
                        styled: entry.styled,
                    });
                    self.pending.push(Work::Children {
                        blocks: &section.epigraphs,
                        index: 0,
                        level: entry.level,
                        fragment: entry.fragment,
                        cite: false,
                        root: false,
                        styled: entry.styled,
                    });
                    if !section.title.is_empty() {
                        self.ready = Some(Entry {
                            kind: Kind::Heading,
                            ..entry
                        });
                        return self.ready;
                    }
                }
                (Kind::Block | Kind::CiteText, Block::Cite(children)) => {
                    let framed = matches!(entry.kind, Kind::Block);
                    if framed {
                        self.pending.push(Work::Entry(Entry {
                            kind: Kind::Gap,
                            ..entry
                        }));
                    }
                    self.pending.push(Work::Children {
                        blocks: children,
                        index: 0,
                        level: entry.level,
                        fragment: 0,
                        cite: true,
                        root: false,
                        styled: false,
                    });
                    if framed {
                        self.ready = Some(Entry {
                            kind: Kind::Gap,
                            ..entry
                        });
                        return self.ready;
                    }
                }
                _ => {
                    self.ready = Some(entry);
                    return self.ready;
                }
            }
        }
        None
    }

    fn enter(&mut self, work: Work<'a>) -> Option<Entry<'a>> {
        Some(match work {
            Work::Entry(entry) => entry,
            Work::Children {
                blocks,
                index,
                level,
                fragment,
                cite,
                root,
                styled,
            } => {
                let block = blocks.get(index)?;
                self.pending.push(Work::Children {
                    blocks,
                    index: index + 1,
                    level,
                    fragment,
                    cite,
                    root,
                    styled,
                });
                Entry {
                    block,
                    kind: if cite
                        && matches!(
                            block,
                            Block::Paragraph(_) | Block::Subtitle(_) | Block::Cite(_)
                        ) {
                        Kind::CiteText
                    } else {
                        Kind::Block
                    },
                    level,
                    styled,
                    fragment: if root {
                        u32::try_from(index).unwrap_or(u32::MAX)
                    } else {
                        fragment
                    },
                }
            }
        })
    }

    pub const fn consume(&mut self) {
        self.ready = None;
    }
}
