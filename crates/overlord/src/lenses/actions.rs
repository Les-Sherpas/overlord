//! A lens's controls (`lens_set` `actions`): the buttons, radio groups, checkboxes, sliders and selects the host draws
//! under the lens, in the chat and on the Dashboard alike. The user sets the inputs, presses a button, and the
//! session that set the lens hears it as one message ([`answer_text`]). A lens is for visual interaction (pick a
//! range, toggle a series, choose a view); a question the user must decide is `question`, in the Questions panel.
//!
//! The rule ([`controls_problem`]): at most [`MAX_CONTROLS`] controls with kebab-case ids, each id once; every list
//! has at least one button, since a button is what sends; at most [`MAX_BUTTONS`] buttons; a radio group or select has
//! 2 to [`MAX_OPTIONS`] options and a slider a range its step divides into at most [`MAX_STEPS`] steps.

use std::collections::BTreeSet;

use overlord_core::Error;
use overlord_core::json::js_trim;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use super::rules::{MAX_NOTE, is_lens_id, js_len};

/// Controls a lens carries.
pub const MAX_CONTROLS: usize = 12;
/// Buttons among them.
pub const MAX_BUTTONS: usize = 4;
/// Options of a radio group or a select, at most.
pub const MAX_OPTIONS: usize = 8;
/// Steps a slider's range divides into, at most.
pub const MAX_STEPS: f64 = 1_000.0;
/// UTF-16 units of a control's label, trimmed.
const MAX_LABEL: usize = 60;

/// One choice of a radio group or a select.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LensOption {
    pub id: String,
    pub label: String,
}

/// One control the host draws, by `kind`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LensControl {
    /// Sends the inputs with its own id. `default` is drawn as the primary button, `danger` as a destructive one.
    Button {
        id: String,
        label: String,
        #[serde(default)]
        default: bool,
        #[serde(default)]
        danger: bool,
    },
    /// One of 2 to 8 options, all visible.
    Radio {
        id: String,
        label: String,
        options: Vec<LensOption>,
        /// The option checked first; the first when none.
        #[serde(default)]
        #[schema(required = true)]
        value: Option<String>,
    },
    /// One of 2 to 8 options in a dropdown, for a longer list.
    Select {
        id: String,
        label: String,
        options: Vec<LensOption>,
        #[serde(default)]
        #[schema(required = true)]
        value: Option<String>,
    },
    /// An on/off input.
    Checkbox {
        id: String,
        label: String,
        #[serde(default)]
        checked: bool,
    },
    /// A number from `min` to `max` by `step`.
    Slider {
        id: String,
        label: String,
        min: f64,
        max: f64,
        step: f64,
        /// Where the handle starts; `min` when none.
        #[serde(default)]
        #[schema(required = true)]
        value: Option<f64>,
    },
}

impl LensControl {
    pub fn id(&self) -> &str {
        match self {
            LensControl::Button { id, .. }
            | LensControl::Radio { id, .. }
            | LensControl::Select { id, .. }
            | LensControl::Checkbox { id, .. }
            | LensControl::Slider { id, .. } => id,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            LensControl::Button { label, .. }
            | LensControl::Radio { label, .. }
            | LensControl::Select { label, .. }
            | LensControl::Checkbox { label, .. }
            | LensControl::Slider { label, .. } => label,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            LensControl::Button { .. } => "button",
            LensControl::Radio { .. } => "radio",
            LensControl::Select { .. } => "select",
            LensControl::Checkbox { .. } => "checkbox",
            LensControl::Slider { .. } => "slider",
        }
    }
}

fn options_problem(at: &str, options: &[LensOption], value: Option<&str>) -> Option<String> {
    if !(2..=MAX_OPTIONS).contains(&options.len()) {
        return Some(format!(
            "{at} has {} options: give 2 to {MAX_OPTIONS}",
            options.len()
        ));
    }
    let mut seen = BTreeSet::new();
    for option in options {
        if !is_lens_id(&option.id) {
            return Some(format!(
                "{at}'s option id `{}` is not kebab-case: use lowercase words joined by dashes",
                option.id
            ));
        }
        if !seen.insert(option.id.as_str()) {
            return Some(format!(
                "{at}'s option id `{}` is named twice: give each option its own id",
                option.id
            ));
        }
        let label = js_trim(&option.label);
        if label.is_empty() || js_len(label) > MAX_LABEL {
            return Some(format!(
                "{at}'s option `{}` needs a label of 1 to {MAX_LABEL} characters",
                option.id
            ));
        }
    }
    value
        .filter(|v| !options.iter().any(|o| o.id == *v))
        .map(|v| format!("{at}'s value `{v}` is none of its options: use one of their ids"))
}

fn control_problem(control: &LensControl) -> Option<String> {
    let at = format!("{} `{}`", control.kind(), control.id());
    if !is_lens_id(control.id()) {
        return Some(format!(
            "{at}: the id is not kebab-case: use lowercase words joined by dashes, at most 64 characters"
        ));
    }
    let label = js_trim(control.label());
    if label.is_empty() || js_len(label) > MAX_LABEL {
        return Some(format!(
            "{at} needs a label of 1 to {MAX_LABEL} characters: the words the user reads"
        ));
    }
    match control {
        LensControl::Radio { options, value, .. } | LensControl::Select { options, value, .. } => {
            options_problem(&at, options, value.as_deref())
        }
        LensControl::Slider {
            min,
            max,
            step,
            value,
            ..
        } => {
            if ![min, max, step].iter().all(|n| n.is_finite()) || min >= max || *step <= 0.0 {
                return Some(format!(
                    "{at} needs finite numbers with min below max and a step above 0"
                ));
            }
            if (max - min) / step > MAX_STEPS {
                return Some(format!(
                    "{at} has over {MAX_STEPS} steps: widen `step`, or narrow the range"
                ));
            }
            value
                .filter(|v| !(*min..=*max).contains(v))
                .map(|v| format!("{at}'s value {v} is outside {min} to {max}"))
        }
        LensControl::Button { .. } | LensControl::Checkbox { .. } => None,
    }
}

/// What is wrong with `controls` naming the fix; `None` when they fit the rule.
pub fn controls_problem(controls: &[LensControl]) -> Option<String> {
    if controls.is_empty() {
        return None;
    }
    if controls.len() > MAX_CONTROLS {
        return Some(format!(
            "a lens has at most {MAX_CONTROLS} controls, not {}: drop some",
            controls.len()
        ));
    }
    let buttons = controls
        .iter()
        .filter(|c| matches!(c, LensControl::Button { .. }))
        .count();
    if buttons == 0 || buttons > MAX_BUTTONS {
        return Some(format!(
            "a lens with controls has 1 to {MAX_BUTTONS} buttons, not {buttons}: a button is what sends the inputs"
        ));
    }
    let mut seen = BTreeSet::new();
    for control in controls {
        if let Some(problem) = control_problem(control) {
            return Some(problem);
        }
        if !seen.insert(control.id()) {
            return Some(format!(
                "the control id `{}` is named twice: give each control its own id",
                control.id()
            ));
        }
    }
    None
}

/// `actions` as `lens set` gives them (a JSON array): the controls, or what is wrong naming the fix.
pub fn parse_controls(text: &str) -> Result<Vec<LensControl>, Error> {
    let controls: Vec<LensControl> = serde_json::from_str(text).map_err(|e| {
        Error::refused(format!(
            "`actions` is a JSON array of controls, each with a `kind` (button, radio, select, checkbox or slider), an `id` and a `label`: {e}"
        ))
    })?;
    match controls_problem(&controls) {
        Some(problem) => Err(Error::refused(problem)),
        None => Ok(controls),
    }
}

/// The message the lens's session hears when the user presses button `action` with `values` (control id → value: a
/// string option id, a boolean or a number) on lens `id` titled `title`. Refused naming the fix for a button the lens
/// has not, a value of the wrong kind or outside its control, and a control the lens has not. An input left out sends
/// its starting value.
pub fn answer_text(
    id: &str,
    title: &str,
    controls: &[LensControl],
    action: &str,
    values: &Map<String, Value>,
    note: Option<&str>,
) -> Result<String, Error> {
    let Some(LensControl::Button { label: pressed, .. }) = controls
        .iter()
        .find(|c| matches!(c, LensControl::Button { .. }) && c.id() == action)
    else {
        return Err(Error::refused(format!(
            "`{action}` is no button of lens `{id}`: press one of its buttons"
        )));
    };
    if let Some(unknown) = values
        .keys()
        .find(|k| !controls.iter().any(|c| c.id() == k.as_str()))
    {
        return Err(Error::refused(format!(
            "`{unknown}` is no control of lens `{id}`: send the ids of its inputs"
        )));
    }
    if note.is_some_and(|n| js_len(n) > MAX_NOTE) {
        return Err(Error::refused(format!(
            "the note is over {MAX_NOTE} characters: shorten it"
        )));
    }
    let mut text = format!(
        "[lens {id}] the user pressed \"{}\" on \"{title}\"",
        js_trim(pressed)
    );
    let wrong = |control: &LensControl, wanted: &str| {
        Error::refused(format!(
            "{} `{}` takes {wanted}",
            control.kind(),
            control.id()
        ))
    };
    for control in controls {
        let sent = values.get(control.id());
        let line = match control {
            LensControl::Button { .. } => continue,
            LensControl::Radio { options, value, .. }
            | LensControl::Select { options, value, .. } => {
                let chosen = match sent {
                    None => value.as_deref().or(options.first().map(|o| o.id.as_str())),
                    Some(Value::String(s)) => Some(s.as_str()),
                    Some(_) => return Err(wrong(control, "one option id as a string")),
                };
                let Some(option) = options.iter().find(|o| Some(o.id.as_str()) == chosen) else {
                    return Err(wrong(control, "the id of one of its options"));
                };
                format!(
                    "{}: {} (`{}`)",
                    js_trim(control.label()),
                    js_trim(&option.label),
                    option.id
                )
            }
            LensControl::Checkbox { checked, .. } => {
                let on = match sent {
                    None => *checked,
                    Some(Value::Bool(b)) => *b,
                    Some(_) => return Err(wrong(control, "true or false")),
                };
                format!(
                    "{}: {}",
                    js_trim(control.label()),
                    if on { "yes" } else { "no" }
                )
            }
            LensControl::Slider {
                min,
                max,
                step,
                value,
                ..
            } => {
                let n = match sent {
                    None => value.unwrap_or(*min),
                    Some(v) => v
                        .as_f64()
                        .filter(|n| (*min..=*max).contains(n))
                        .ok_or_else(|| wrong(control, &format!("a number from {min} to {max}")))?,
                };
                let on_step = ((n - min) / step).round() * step + min;
                if (n - on_step).abs() > step * 1e-6 {
                    return Err(wrong(control, &format!("a multiple of {step} from {min}")));
                }
                format!("{}: {n}", js_trim(control.label()))
            }
        };
        text.push_str("\n- ");
        text.push_str(&line);
    }
    if let Some(note) = note.map(js_trim).filter(|n| !n.is_empty()) {
        text.push_str("\nNote: ");
        text.push_str(note);
    }
    Ok(text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    const ALL: &str = r#"[
      {"kind":"radio","id":"view","label":"View","options":[{"id":"bar","label":"Bars"},{"id":"line","label":"Line"}]},
      {"kind":"select","id":"range","label":"Range","options":[{"id":"7d","label":"7 days"},{"id":"30d","label":"30 days"}],"value":"30d"},
      {"kind":"checkbox","id":"logarithmic","label":"Log scale","checked":true},
      {"kind":"slider","id":"bins","label":"Bins","min":5,"max":50,"step":5,"value":20},
      {"kind":"button","id":"apply","label":"Apply","default":true},
      {"kind":"button","id":"reset","label":"Reset","danger":true}
    ]"#;

    #[test]
    fn one_control_of_each_kind_is_accepted() {
        let controls = parse_controls(ALL).unwrap();
        assert_eq!(controls.len(), 6);
        assert_eq!(parse_controls("[]").unwrap(), []);
    }

    #[test]
    fn a_list_that_breaks_the_rule_is_refused_with_the_fix() {
        let refused = |text: &str| parse_controls(text).unwrap_err().message().to_owned();
        let radio = r#"{"kind":"radio","id":"v","label":"V","options":[{"id":"a","label":"A"},{"id":"b","label":"B"}]}"#;
        let button = r#"{"kind":"button","id":"go","label":"Go"}"#;
        assert!(refused(&format!("[{radio}]")).contains("1 to 4 buttons, not 0"));
        assert!(refused(&format!("[{button},{button}]")).contains("named twice"));
        assert!(
            refused(&format!(
                r#"[{{"kind":"radio","id":"v","label":"V","options":[{{"id":"a","label":"A"}}]}},{button}]"#
            ))
            .contains("2 to 8")
        );
        assert!(
            refused(&format!(
                r#"[{{"kind":"slider","id":"s","label":"S","min":0,"max":100000,"step":1}},{button}]"#
            ))
            .contains("steps")
        );
        assert!(
            refused(&format!(
                r#"[{{"kind":"checkbox","id":"Bad Id","label":"C"}},{button}]"#
            ))
            .contains("not kebab-case")
        );
        assert!(
            refused(r#"[{"kind":"dial","id":"d","label":"D"}]"#)
                .contains("`actions` is a JSON array")
        );
        assert!(
            refused(&format!(
                r#"[{button},{{"kind":"button","id":"x","label":"X","oops":1}}]"#
            ))
            .contains("`actions` is a JSON array")
        );
    }

    #[test]
    fn a_press_reads_back_the_inputs_with_their_starting_values_for_what_is_left_out() {
        let controls = parse_controls(ALL).unwrap();
        let values = json!({"view": "line", "logarithmic": false});
        let text = answer_text(
            "sales",
            "Sales",
            &controls,
            "apply",
            values.as_object().unwrap(),
            Some(" now "),
        )
        .unwrap();
        assert_eq!(
            text,
            "[lens sales] the user pressed \"Apply\" on \"Sales\"\n- View: Line (`line`)\n- Range: 30 days (`30d`)\n- Log scale: no\n- Bins: 20\nNote: now"
        );
    }

    #[test]
    fn a_press_that_does_not_fit_the_lens_is_refused() {
        let controls = parse_controls(ALL).unwrap();
        let press = |action: &str, values: Value| {
            answer_text(
                "s",
                "S",
                &controls,
                action,
                values.as_object().unwrap(),
                None,
            )
            .unwrap_err()
            .message()
            .to_owned()
        };
        assert!(press("view", json!({})).contains("is no button"));
        assert!(press("apply", json!({"ghost": 1})).contains("is no control"));
        assert!(press("apply", json!({"view": "pie"})).contains("one of its options"));
        assert!(press("apply", json!({"logarithmic": "yes"})).contains("true or false"));
        assert!(press("apply", json!({"bins": 51})).contains("from 5 to 50"));
        assert!(press("apply", json!({"bins": 22})).contains("multiple of 5"));
    }
}
