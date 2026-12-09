//! Valve's text key-value format: quoted names, each followed by a quoted value
//! or a braced block. Names compare without case, as Steam writes them both
//! ways.

#[derive(Debug, Default)]
pub(crate) struct Block(Vec<(String, Value)>);

#[derive(Debug)]
enum Value {
    Text(String),
    Block(Block),
}

impl Block {
    pub(crate) fn text(&self, name: &str) -> Option<&str> {
        self.entries().find_map(|(key, value)| match value {
            Value::Text(text) if key.eq_ignore_ascii_case(name) => Some(text.as_str()),
            _ => None,
        })
    }

    pub(crate) fn block(&self, name: &str) -> Option<&Block> {
        self.blocks()
            .find_map(|(key, block)| key.eq_ignore_ascii_case(name).then_some(block))
    }

    pub(crate) fn blocks(&self) -> impl Iterator<Item = (&str, &Block)> {
        self.entries().filter_map(|(key, value)| match value {
            Value::Block(block) => Some((key.as_str(), block)),
            Value::Text(_) => None,
        })
    }

    fn entries(&self) -> impl Iterator<Item = &(String, Value)> {
        self.0.iter()
    }
}

enum Token {
    Text(String),
    Open,
    Close,
}

fn tokens(source: &str) -> impl Iterator<Item = Token> + '_ {
    let mut characters = source.chars().peekable();
    std::iter::from_fn(move || {
        loop {
            match characters.next()? {
                '{' => return Some(Token::Open),
                '}' => return Some(Token::Close),
                '"' => {
                    let mut text = String::new();
                    while let Some(character) = characters.next() {
                        match character {
                            '"' => break,
                            '\\' => text.extend(characters.next()),
                            other => text.push(other),
                        }
                    }
                    return Some(Token::Text(text));
                }
                '/' if characters.peek() == Some(&'/') => {
                    characters.by_ref().find(|character| *character == '\n');
                }
                _ => {}
            }
        }
    })
}

/// Reads as much as is well formed; a file cut short yields what came first.
pub(crate) fn parse(source: &str) -> Block {
    let mut open: Vec<(String, Block)> = Vec::new();
    let mut current = Block::default();
    let mut name: Option<String> = None;
    for token in tokens(source) {
        match token {
            Token::Text(text) => match name.take() {
                Some(name) => current.0.push((name, Value::Text(text))),
                None => name = Some(text),
            },
            Token::Open => {
                let name = name.take().unwrap_or_default();
                open.push((name, std::mem::take(&mut current)));
            }
            Token::Close => {
                let Some((name, mut parent)) = open.pop() else {
                    break;
                };
                parent.0.push((name, Value::Block(current)));
                current = parent;
            }
        }
    }
    while let Some((name, mut parent)) = open.pop() {
        parent.0.push((name, Value::Block(current)));
        current = parent;
    }
    current
}
