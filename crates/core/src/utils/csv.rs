/// Escape one CSV cell. Text that could be interpreted as a spreadsheet formula
/// is prefixed with a single quote before RFC 4180 quoting.
pub fn escape_csv_cell(value: &str) -> String {
    let formula_safe = if value
        .chars()
        .next()
        .is_some_and(|ch| matches!(ch, '=' | '+' | '-' | '@' | '\t' | '\r'))
    {
        format!("'{value}")
    } else {
        value.to_owned()
    };

    if formula_safe
        .chars()
        .any(|ch| matches!(ch, ',' | '"' | '\n' | '\r'))
    {
        format!("\"{}\"", formula_safe.replace('"', "\"\""))
    } else {
        formula_safe
    }
}
