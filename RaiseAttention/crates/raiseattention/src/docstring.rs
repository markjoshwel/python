//! the exceptions a docstring declares
//!
//! reads meadow's `raises:` section, and google, numpy, sphinx and epytext style ones too

/// what starts a line that declares one exception, in sphinx's style and in epytext's
const FIELDS: [&str; 4] = [":raises ", ":raise ", "@raises ", "@raise "];

/// the classes a docstring says its function raises, by their last name
pub fn declared(docstring: &str) -> Vec<String> {
    let lines: Vec<&str> = docstring.lines().collect();
    let mut classes = Vec::new();

    for (index, line) in lines.iter().enumerate() {
        let text = line.trim();

        // sphinx: `:raises ValueError: if ...`, and epytext: `@raise ValueError: if ...`
        if let Some(rest) = FIELDS.iter().find_map(|field| text.strip_prefix(field)) {
            push(&mut classes, rest.split(':').next().unwrap_or(""));
            continue;
        }

        let lower = text.to_lowercase();
        let Some(after) = lower.strip_prefix("raises") else {
            continue;
        };
        if !(after.is_empty() || after.starts_with(':')) {
            continue;
        }

        // meadow allows one declaration after the colon: raises: `ValueError`
        push(
            &mut classes,
            text[text.len() - after.len()..].trim_start_matches(':'),
        );
        section(&lines[index + 1..], indent(line), &mut classes);
    }

    classes.sort();
    classes.dedup();
    classes
}

/// whether a docstring has anything to say of what's raised, if only `raises: nothing`
pub fn states(docstring: &str) -> bool {
    docstring.lines().any(|line| {
        let text = line.trim().to_lowercase();
        FIELDS.iter().any(|field| text.starts_with(field))
            || text
                .strip_prefix("raises")
                .is_some_and(|after| after.is_empty() || after.starts_with(':'))
    })
}

/// the declarations under a raises header
fn section(lines: &[&str], header: usize, classes: &mut Vec<String>) {
    let mut numpy = false;
    let mut members = None;

    for (index, line) in lines.iter().enumerate() {
        let text = line.trim();
        if text.is_empty() {
            continue;
        }

        let depth = indent(line);
        let dashes =
            |text: &str| !text.is_empty() && text.chars().all(|character| character == '-');

        if depth == header && dashes(text) {
            numpy = true;
        } else if numpy {
            // a numpy section ends at the next underlined header
            let next = lines.get(index + 1).map_or("", |line| line.trim());
            if depth < header || (depth == header && dashes(next)) {
                break;
            }
            if depth == header {
                push(classes, text);
            }
        } else {
            if depth <= header {
                break;
            }
            if depth == *members.get_or_insert(depth) {
                push(classes, text.split(':').next().unwrap_or(""));
            }
        }
    }
}

/// add what looks like exception classes in a declaration: `ValueError`, `a.B, C`
fn push(classes: &mut Vec<String>, declaration: &str) {
    for name in declaration.split([',', '|']) {
        let name = name.trim().trim_matches('`').trim();
        let last = name.rsplit('.').next().unwrap_or("");

        let dotted = name
            .chars()
            .all(|character| character.is_alphanumeric() || "._".contains(character));
        if dotted && last.starts_with(char::is_uppercase) {
            classes.push(last.into());
        }
    }
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

#[cfg(test)]
mod tests {
    use super::{declared, states};

    #[test]
    fn meadow() {
        let docstring = "
            bake a cake

            arguments:
                `cake: Cake`
                    the cake

            raises:
                `OvenError`
                    if the oven can't reach the cake's temperature
                    `NotThis` is prose
                `kitchen.ValueError`
                    if the cake has no ingredients

            returns: `Slice`
                the first slice
        ";

        assert_eq!(declared(docstring), ["OvenError", "ValueError"]);
        assert_eq!(
            declared("x\n\nraises: `KeyError`\n    if missing"),
            ["KeyError"]
        );
    }

    #[test]
    fn google_numpy_and_sphinx() {
        let google = "Do it.\n\nRaises:\n    ValueError: if bad.\n        More.\n    OSError: if worse.\n\nReturns:\n    int\n";
        let numpy = "Do it.\n\nRaises\n------\nValueError\n    If bad.\nOSError\n    If worse.\n\nReturns\n-------\nint\n";
        let sphinx = "Do it.\n\n:raises ValueError: if bad\n:raises OSError: if worse\n";
        let epytext = "Do it.\n\n@raise ValueError: if bad\n@raises OSError: if worse\n";

        for docstring in [google, numpy, sphinx, epytext] {
            assert_eq!(declared(docstring), ["OSError", "ValueError"]);
            assert!(states(docstring));
        }
    }

    #[test]
    fn prose_is_not_a_section() {
        assert!(declared("raises the roof when Called").is_empty());
    }
}
