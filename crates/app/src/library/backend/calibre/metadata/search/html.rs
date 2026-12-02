//! HTML comment text is tokenized, entity-decoded and never rendered or searched as markup.

use html5ever::{
    tendril::StrTendril,
    tokenizer::{
        BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
    },
};
use std::cell::{Cell, RefCell};

struct Text {
    value: RefCell<String>,
    hidden: Cell<bool>,
}

impl TokenSink for Text {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        match token {
            Token::CharacterTokens(text) if !self.hidden.get() => {
                self.value.borrow_mut().push_str(&text);
            }
            Token::TagToken(tag) => {
                if matches!(tag.name.as_ref(), "script" | "style") {
                    self.hidden.set(tag.kind == TagKind::StartTag);
                    if tag.kind == TagKind::StartTag {
                        return TokenSinkResult::RawData(if tag.name.as_ref() == "script" {
                            html5ever::tokenizer::states::RawKind::ScriptData
                        } else {
                            html5ever::tokenizer::states::RawKind::Rawtext
                        });
                    }
                }
                if !self.hidden.get()
                    && matches!(
                        tag.name.as_ref(),
                        "p" | "div" | "br" | "li" | "h1" | "h2" | "h3" | "tr" | "td" | "blockquote"
                    )
                {
                    self.value.borrow_mut().push(' ');
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

pub(super) fn plain(value: &str) -> String {
    let sink = Text {
        value: RefCell::new(String::with_capacity(value.len())),
        hidden: Cell::new(false),
    };
    let tokenizer = Tokenizer::new(sink, TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(value));
    let result = tokenizer.feed(&input);
    // There is no script executor; all tokens are consumed solely for their human text.
    if matches!(result, html5ever::tokenizer::TokenizerResult::Done) {
        tokenizer.end();
    }
    tokenizer.sink.value.into_inner()
}
