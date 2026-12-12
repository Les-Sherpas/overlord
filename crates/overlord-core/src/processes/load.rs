//! [`segments`] and its `command_words`: which words of a command line are the commands it
//! runs. The one definition both readers of a command line share: the guard's build detector falls back on it, and the
//! process queue prices each segment it returns (`overlord::processes::load`).

use crate::json::is_js_space;

/// Words that run the command after them; `timeout` and `nice` take more (a duration, a `-n` value), handled apart.
const PREFIX: [&str; 6] = ["!", "command", "env", "exec", "sudo", "time"];

/// The words of every `&`/`|`/`;`/newline-separated segment, its leading words that are not the command dropped.
pub fn segments(command: &str) -> Vec<Vec<&str>> {
    command
        .split(['&', '|', ';', '\n'])
        .map(command_words)
        .filter(|words| !words.is_empty())
        .collect()
}

/// `ASSIGN`, `^[A-Za-z_][A-Za-z0-9_]*=`: a shell assignment in front of a command, not the command.
fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn command_words(segment: &str) -> Vec<&str> {
    let mut words: Vec<&str> = segment
        .split(is_js_space)
        .filter(|w| !w.is_empty())
        .collect();
    let mut at = 0;
    while let Some(&word) = words.get(at) {
        if is_assignment(word) || PREFIX.contains(&word) {
            at += 1;
        } else if word == "cd" {
            at += 2;
        } else if word == "timeout" {
            at += 1;
            // Its flags (`-k` and `-s` take a value), then its duration.
            while let Some(&flag) = words.get(at).filter(|w| w.starts_with('-')) {
                at += if flag == "-k" || flag == "-s" { 2 } else { 1 };
            }
            at += 1;
        } else if word == "nice" {
            at += if words.get(at + 1) == Some(&"-n") {
                3
            } else {
                1
            };
        } else {
            break;
        }
    }
    words.drain(..at.min(words.len()));
    words
}

#[cfg(test)]
mod tests {
    use super::segments;

    #[test]
    fn segments_keep_each_commands_own_words() {
        assert_eq!(
            segments("FOO=1 timeout -k 5 30 bun test | cat; cd web && nice -n 5 bunx biome ci"),
            vec![
                vec!["bun", "test"],
                vec!["cat"],
                vec!["bunx", "biome", "ci"]
            ]
        );
        assert_eq!(segments(""), Vec::<Vec<&str>>::new());
    }
}
