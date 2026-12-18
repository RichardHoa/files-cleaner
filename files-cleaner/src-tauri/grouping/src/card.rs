//! Files worded differently but about the same subject get the same topic,
//! which is what groups them.

use serde::{Deserialize, Serialize};

use crate::read::{Content, READER_VERSION};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    /// In the file's own language.
    pub topic: String,
    pub kind: String,
    pub summary: String,
}

impl Card {
    /// Normalized so that files with equal keys always group.
    pub fn topic_key(&self) -> Option<String> {
        let key = self
            .topic
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        (!key.is_empty()).then_some(key)
    }

    /// Falls back on the name, so a file with an empty card can still be
    /// compared.
    pub fn text(&self, name: &str) -> String {
        let text = [&self.topic, &self.kind, &self.summary]
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(". ");
        if text.is_empty() {
            name.to_string()
        } else {
            text
        }
    }
}

/// Small models add prose or a code fence around the JSON. An unusable reply is
/// an empty card.
pub fn parse_card(reply: &str) -> Card {
    let json = match (reply.find('{'), reply.rfind('}')) {
        (Some(a), Some(b)) if a < b => &reply[a..=b],
        _ => return Card::default(),
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Card::default();
    };
    let field = |k: &str| {
        value
            .get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    Card {
        topic: field("topic"),
        kind: field("type"),
        summary: field("summary"),
    }
}

/// Characters of content the LLM reads: fewer than are read, since
/// Vietnamese takes more tokens per character than English.
const LLM_CHARS: usize = 1200;

const SYSTEM: &str = "You label files so they can be sorted into folders. Reply with one JSON object and nothing else.";

const INSTRUCTIONS: &str = "Reply with a JSON object with these keys:\n\
\"topic\": the course, project, organization, person, product or subject this file belongs to, \
in 1 to 4 words, in the file's language. Name it as a person would name a folder for it, so related files \
get the same topic: when the file gives a full name and a code, use the full name (\"Linear Algebra\", not \"MATH221\"); \
use the broad subject rather than one part of it (\"TOEFL\", not \"TOEFL Listening Section 2\"). \
Look for it in the title, headers and first lines as well as the file name. \"\" if unclear.\n\
\"type\": what kind of document it is, in 1 to 3 English words (e.g. \"invoice\", \"lecture notes\", \"resume\").\n\
\"summary\": one short sentence on what the file is about, in the file's language.";

/// Part of each stored card's key: changing the prompt or the reader reads
/// every file again.
pub fn prompt_id() -> String {
    let id =
        blake3::hash(format!("{SYSTEM}\n{INSTRUCTIONS}\n{LLM_CHARS}\n{READER_VERSION}").as_bytes());
    id.to_hex()[..8].to_string()
}

pub fn chat(content: &Content) -> Chat {
    let body = if content.body.is_empty() {
        "(none: only the file name is known; leave topic empty unless the name makes it obvious)"
            .to_string()
    } else {
        content.body.chars().take(LLM_CHARS).collect()
    };
    let user = format!(
        "File name: {}\n\
         Start of the file:\n\"\"\"\n{body}\n\"\"\"\n\n{INSTRUCTIONS}",
        content.name
    );
    Chat {
        system: SYSTEM,
        user,
    }
}

pub struct Chat {
    pub system: &'static str,
    pub user: String,
}

impl Chat {
    pub fn chatml(&self) -> String {
        format!(
            "<|im_start|>system\n{}<|im_end|>\n<|im_start|>user\n{}<|im_end|>\n<|im_start|>assistant\n",
            self.system, self.user
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(topic: &str, kind: &str, summary: &str) -> Card {
        Card {
            topic: topic.to_string(),
            kind: kind.to_string(),
            summary: summary.to_string(),
        }
    }

    #[test]
    fn a_reply_is_read_as_a_card_or_as_an_empty_one_without_failing() {
        let full = card("Linear Algebra", "lecture notes", "Eigenvalues.");
        let rows = [
            (
                "well formed",
                r#"{"topic":"Linear Algebra","type":"lecture notes","summary":"Eigenvalues."}"#,
                full.clone(),
            ),
            (
                "prose and a code fence around it",
                "Sure! ```json\n{\"topic\": \"Linear Algebra\", \"type\": \"lecture notes\", \"summary\": \"Eigenvalues.\"}\n``` Hope this helps.",
                full,
            ),
            (
                "padded fields",
                r#"{"topic":"  Bánh mì  ","type":" recipe ","summary":""}"#,
                card("Bánh mì", "recipe", ""),
            ),
            (
                "missing fields",
                r#"{"topic":"IELTS"}"#,
                card("IELTS", "", ""),
            ),
            (
                "fields of the wrong type",
                r#"{"topic":5,"type":null,"summary":["x"]}"#,
                Card::default(),
            ),
            ("empty", "", Card::default()),
            ("garbage", "I can't tell what this file is.", Card::default()),
            ("braces the wrong way round", "} oops {", Card::default()),
            ("braces around no JSON", "{not json}", Card::default()),
            ("cut off by the token limit", r#"{"topic":"Linear Alg"#, Card::default()),
            (
                "two objects",
                r#"{"topic":"A"} or {"topic":"B"}"#,
                Card::default(),
            ),
            ("a JSON array", r#"[{"topic":"A"}]"#, card("A", "", "")),
        ];
        for (case, reply, expected) in rows {
            assert_eq!(parse_card(reply), expected, "{case}");
        }
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        /// Mostly JSON-shaped, so the parser gets past finding the braces.
        fn reply() -> impl Strategy<Value = String> {
            prop_oneof![
                any::<String>(),
                "[{}\\[\\]\":, a-z0-9\\\\]{0,40}",
                (
                    "[a-z ]{0,6}",
                    "(topic|type|summary)",
                    ".{0,12}",
                    "[ }\\]]{0,2}"
                )
                    .prop_map(|(before, key, value, end)| format!(
                        "{before}{{\"{key}\":{value}{end}"
                    )),
            ]
        }

        proptest! {
            #[test]
            fn a_card_reply_of_any_text_is_read_without_panicking(reply in reply()) {
                let card = parse_card(&reply);
                for field in [&card.topic, &card.kind, &card.summary] {
                    prop_assert_eq!(field.trim(), field.as_str());
                }
            }
        }
    }
}
