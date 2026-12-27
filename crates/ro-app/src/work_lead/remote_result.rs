//! What a remote run found, as the plain text that goes to the computer that
//! asked for it: the objects as they stand at its end, and where they come from.
use ro_core::work::{
    artifact::{WorkArtifactDataV1, WorkArtifactV1, WorkCellValue, WorkEvidenceLink},
    runtime::{WorkExecutionFact, WorkStepKindV1},
    WorkArtifactId,
};
use zeroize::Zeroizing;

/// The most bytes a result has. What is longer is cut there.
pub const MAX_RESULT_BYTES: usize = 256 * 1024;

/// Stands alone on the last line of a result that was cut.
const CUT: &str = "\n…";

/// The text of what `execution` made, None when it made nothing to read.
pub(super) fn text(execution: &WorkExecutionFact) -> Option<Zeroizing<String>> {
    let objects = objects(execution);
    let parts: Vec<Zeroizing<String>> = objects
        .iter()
        .map(|object| part(object))
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    let sources = sources(execution, &objects).join("\n");
    // As long as it gets, so that no shorter copy is left behind as it grows.
    let most = parts.iter().map(|part| part.len() + 2).sum::<usize>() + sources.len();
    let mut out = Zeroizing::new(String::with_capacity(most));
    for part in parts.iter().map(|part| part.as_str()).chain([&*sources]) {
        if !out.is_empty() && !part.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(part);
    }
    cut(&mut out);
    Some(out)
}

/// Cuts `text` between two letters, so that it fits with the mark of that.
fn cut(text: &mut String) {
    if text.len() > MAX_RESULT_BYTES {
        text.truncate(text.floor_char_boundary(MAX_RESULT_BYTES - CUT.len()));
        text.push_str(CUT);
    }
}

/// The objects the run placed, oldest first, each in its newest version. What a
/// page gave it to read is a source, not an object.
fn objects(execution: &WorkExecutionFact) -> Vec<&WorkArtifactV1> {
    let placed = execution
        .steps
        .iter()
        .filter(|step| matches!(step.kind, WorkStepKindV1::Publish))
        .flat_map(|step| &step.artifacts);
    let placed: Vec<&WorkArtifactV1> = placed
        .filter_map(|id| execution.artifacts.iter().find(|made| made.id == *id))
        .collect();
    let revised: Vec<WorkArtifactId> = placed.iter().filter_map(|made| made.revises).collect();
    placed
        .into_iter()
        .filter(|made| !revised.contains(&made.id))
        .collect()
}

/// An object's title and its text, one line for each row of a table.
fn part(object: &WorkArtifactV1) -> Zeroizing<String> {
    let text = Zeroizing::new(match &object.data {
        WorkArtifactDataV1::Table { columns, rows } => {
            let rows = rows.iter().map(|row| row.join(" · "));
            lines([columns.join(" · ")].into_iter().chain(rows))
        }
        WorkArtifactDataV1::Comparison {
            criteria,
            alternatives,
        } => {
            let rows = alternatives
                .iter()
                .map(|one| format!("{}: {}", one.name, one.values.join(" · ")));
            lines([criteria.join(" · ")].into_iter().chain(rows))
        }
        WorkArtifactDataV1::Sheet {
            columns,
            rows,
            note,
        } => {
            let names: Vec<String> = columns
                .iter()
                .map(
                    |column| match column.unit.as_deref().or(column.currency.as_deref()) {
                        Some(unit) => format!("{} ({unit})", column.label),
                        None => column.label.clone(),
                    },
                )
                .collect();
            let rows = rows.iter().map(|row| row.cells.join(" · "));
            lines(
                [names.join(" · ")]
                    .into_iter()
                    .chain(rows)
                    .chain(note.clone()),
            )
        }
        WorkArtifactDataV1::ComparisonMatrix {
            subjects,
            criteria,
            cells,
            notes,
        } => {
            let names: Vec<&str> = criteria.iter().map(|one| one.name.as_str()).collect();
            let rows = subjects.iter().zip(cells).map(|(subject, row)| {
                let row: Vec<String> = row
                    .iter()
                    .map(|cell| match cell.note.as_deref() {
                        Some(note) => format!("{} ({note})", value(&cell.value)),
                        None => value(&cell.value),
                    })
                    .collect();
                format!("{}: {}", subject.name, row.join(" · "))
            });
            lines(
                [names.join(" · ")]
                    .into_iter()
                    .chain(rows)
                    .chain(notes.iter().cloned()),
            )
        }
        data => data.plain_text(),
    });
    let (title, text) = (object.title.trim(), text.trim());
    // A reply is often titled by its own headline.
    Zeroizing::new(if text.lines().next() == Some(title) {
        text.to_owned()
    } else if text.is_empty() {
        String::new()
    } else {
        format!("{title}\n{text}")
    })
}

fn lines(lines: impl Iterator<Item = String>) -> String {
    lines
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn value(value: &WorkCellValue) -> String {
    match value {
        WorkCellValue::Text { text } => text.clone(),
        WorkCellValue::Measurement { value } => value.clone(),
        WorkCellValue::Money {
            amount, currency, ..
        } => format!("{amount} {currency}"),
        WorkCellValue::Rating { value } => value.to_string(),
        WorkCellValue::Presence { present: true } => "✓".into(),
        WorkCellValue::Presence { present: false } => "✗".into(),
        WorkCellValue::Unknown => "–".into(),
    }
}

/// The addresses `objects` rest on, each once, in the order they name them.
fn sources<'a>(execution: &'a WorkExecutionFact, objects: &[&WorkArtifactV1]) -> Vec<&'a str> {
    let mut out: Vec<&str> = Vec::new();
    for link in objects.iter().flat_map(|object| &object.evidence) {
        if let Some(url) = address(execution, link).filter(|url| !out.contains(url)) {
            out.push(url);
        }
    }
    out
}

/// Where `link` leads: a result of a search, or the page that was read.
fn address<'a>(execution: &'a WorkExecutionFact, link: &WorkEvidenceLink) -> Option<&'a str> {
    let mut searches = execution.provider_evidence.iter();
    if let Some(search) = searches.find(|record| record.id == link.extraction_id) {
        let at = usize::from(link.source_id).checked_sub(1)?;
        let citation = search.evidence.citations.get(at)?;
        return Some(&citation.url);
    }
    execution.steps.iter().find_map(|step| {
        let WorkStepKindV1::Read { url, .. } = &step.kind else {
            return None;
        };
        let mut gave = execution
            .artifacts
            .iter()
            .filter(|made| step.artifacts.contains(&made.id))
            .flat_map(|made| &made.evidence);
        gave.any(|given| given.extraction_id == link.extraction_id)
            .then_some(url.as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn made(title: &str, data: serde_json::Value) -> WorkArtifactV1 {
        let id = WorkArtifactId::generate().to_string();
        serde_json::from_value(json!({
            "version": 1, "id": id, "execution": id, "node": id, "attempt": id,
            "output": "result", "title": title, "data": data, "evidence": [],
            "review": "mechanical", "presentation": "automatic",
        }))
        .unwrap()
    }

    #[test]
    fn a_table_has_one_line_for_each_row() {
        let cases = [
            (
                json!({"kind": "table", "columns": ["Plan", "Price"],
                    "rows": [["CX22", "3.79"], ["CX32", "6.80"]]}),
                "T\nPlan · Price\nCX22 · 3.79\nCX32 · 6.80",
            ),
            (
                json!({"kind": "comparison", "criteria": ["Price", "Cores"],
                    "alternatives": [{"name": "CX22", "values": ["3.79", "2"]}]}),
                "T\nPrice · Cores\nCX22: 3.79 · 2",
            ),
            (
                json!({"kind": "sheet", "columns": [
                        {"label": "Plan", "kind": "text"},
                        {"label": "Price", "kind": "number", "unit": "EUR"}],
                    "rows": [{"cells": ["CX22", "3.79"]}], "note": "A month"}),
                "T\nPlan · Price (EUR)\nCX22 · 3.79\nA month",
            ),
        ];
        for (data, text) in cases {
            assert_eq!(part(&made("T", data)).as_str(), text);
        }
        let reply = json!({"kind": "reply", "headline": "T", "text": "It is so."});
        assert_eq!(part(&made("T", reply)).as_str(), "T\nIt is so.");
    }

    #[test]
    fn nothing_of_a_result_is_printed() {
        use super::super::remote::RemoteEnd;
        let text = Zeroizing::new("canary".to_owned());
        let shown = format!("{:?} {:?}", RemoteEnd::Finished { text }, RemoteEnd::Spent);
        assert_eq!(shown, "Finished([text redacted]) Spent");
    }

    #[test]
    fn a_long_result_is_cut_at_a_letter() {
        let fits = "é".repeat(MAX_RESULT_BYTES / 2);
        let mut text = fits.clone();
        cut(&mut text);
        assert_eq!(text, fits);
        for long in [format!("{fits}a"), format!("a{fits}")] {
            let mut text = long.clone();
            cut(&mut text);
            assert!(text.len() <= MAX_RESULT_BYTES && text.len() > MAX_RESULT_BYTES - 4);
            let kept = text.strip_suffix("\n…").unwrap();
            assert!(long.starts_with(kept));
        }
    }
}
