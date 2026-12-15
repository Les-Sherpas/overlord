//! [`segments`] and its `command_words`: which words of a command line are the commands it
//! runs. The one definition both readers of a command line share: the guard's build detector falls back on it, and the
//! process queue prices each segment it returns (`overlord::processes::load`).

use crate::guard::rules::context::assignment;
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

fn command_words(segment: &str) -> Vec<&str> {
    let mut words: Vec<&str> = segment
        .split(is_js_space)
        .filter(|w| !w.is_empty())
        .collect();
    let mut at = 0;
    while let Some(&word) = words.get(at) {
        if assignment(word).is_some() || PREFIX.contains(&word) {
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

    #[test]
    fn segments_drop_an_appending_assignment_as_the_guard_does() {
        assert_eq!(
            segments("PATH+=:/x cargo test"),
            vec![vec!["cargo", "test"]]
        );
    }
}
