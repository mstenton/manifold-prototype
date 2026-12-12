/// What a search engine thinks `text` might be the start of. Answered with a
/// `Vec<String>` of what is known now, which is empty while it is being asked.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SuggestRequest {
    pub text: String,
}
