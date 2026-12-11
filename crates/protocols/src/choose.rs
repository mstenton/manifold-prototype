/// The lines a person chose from content handed in (§7.2), in the order they
/// were chosen. Domain terms: it names no descriptor and no program.
pub struct ChooseRequest {
    pub lines: Vec<String>,
}
