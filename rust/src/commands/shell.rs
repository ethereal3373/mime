//! shell.rs - reading a command line the way Bash or PowerShell does, as far as it
//! matters for "which programs does this start?". Nothing is run.

/// The simple commands in a command line, each as its words. Quotes are removed;
/// comments, redirections and here-documents (text, not commands) are left out.
/// A command has at least one word.
pub fn commands(text: &str, bash: bool) -> Vec<Vec<String>> {
    let mut reader = Reader {
        letters: text.chars().collect(),
        at: 0,
        bash,
        commands: vec![Vec::new()],
        word: None,
        here_documents: Vec::new(),
    };
    while let Some(letter) = reader.next() {
        reader.read(letter);
    }
    reader.end_word();
    reader.commands.retain(|words| !words.is_empty());
    reader.commands
}

struct Reader {
    letters: Vec<char>,
    /// The next letter to read.
    at: usize,
    bash: bool,
    commands: Vec<Vec<String>>,
    /// The word that is being read. (None is not the same as an empty one: "")
    word: Option<String>,
    /// The end marks of here-documents that begin on the next line.
    here_documents: Vec<String>,
}

impl Reader {
    fn next(&mut self) -> Option<char> {
        let letter = self.peek()?;
        self.at += 1;
        Some(letter)
    }

    fn peek(&self) -> Option<char> {
        self.letters.get(self.at).copied()
    }

    fn skip_while(&mut self, wanted: impl Fn(char) -> bool) {
        while self.peek().is_some_and(&wanted) {
            self.at += 1;
        }
    }

    fn add(&mut self, letter: char) {
        self.word.get_or_insert_default().push(letter);
    }

    fn end_word(&mut self) {
        if let (Some(word), Some(command)) = (self.word.take(), self.commands.last_mut()) {
            command.push(word);
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        self.commands.push(Vec::new());
    }

    fn read(&mut self, letter: char) {
        let next = self.peek();
        match letter {
            '@' if !self.bash && self.word.is_none() && matches!(next, Some('\'' | '"')) => {
                self.here_string();
            }
            '\'' | '"' => self.quoted(letter),
            '\\' if self.bash => self.backslash(),
            '`' if !self.bash && next == Some('\n') => self.at += 1, // the line goes on
            '#' if self.word.is_none() => self.skip_while(|letter| letter != '\n'),
            '<' if self.bash
                && next == Some('<')
                && self.letters.get(self.at + 1) != Some(&'<') =>
            {
                self.here_document();
            }
            '<' | '>' => {
                self.end_word();
                if next == Some('&') {
                    self.at += 1; // 2>&1
                }
            }
            '\n' => {
                self.end_command();
                self.skip_here_documents();
            }
            '&' if next == Some('>') => {} // &> file
            ';' | '|' | '&' | '(' | ')' => self.end_command(),
            letter if letter.is_whitespace() => self.end_word(),
            letter => self.add(letter),
        }
    }

    /// Everything up to the closing quote belongs to the word.
    fn quoted(&mut self, quote: char) {
        self.word.get_or_insert_default();
        let escape = if self.bash { '\\' } else { '`' };
        while let Some(letter) = self.next() {
            if letter == quote {
                return;
            }
            let escapes = quote == '"' && letter == escape;
            match self.peek() {
                Some(escaped @ ('"' | '$' | '\\' | '`')) if escapes => {
                    self.add(escaped);
                    self.at += 1;
                }
                _ => self.add(letter),
            }
        }
    }

    /// Bash: the next letter means nothing special. (A path like C:\games keeps its
    /// backslash, though Bash would drop it: that is what was meant.)
    fn backslash(&mut self) {
        match self.peek() {
            Some('\n') => self.at += 1, // the line goes on
            Some(letter @ (' ' | '"' | '\'' | '\\' | '(' | ')' | '&')) => {
                self.add(letter);
                self.at += 1;
            }
            _ => self.add('\\'),
        }
    }

    /// PowerShell: @' ... '@ is one word, over several lines.
    fn here_string(&mut self) {
        let Some(quote) = self.next() else { return };
        let rest = &self.letters[self.at..];
        let close = ['\n', quote, '@'];
        let length = rest
            .windows(close.len())
            .position(|part| part == close)
            .unwrap_or(rest.len());
        self.word = Some(rest[..length].iter().collect());
        self.at = (self.at + length + close.len()).min(self.letters.len());
    }

    /// Bash: <<EOF. The text itself begins on the next line.
    fn here_document(&mut self) {
        self.end_word();
        self.at += 1; // the second <
        self.skip_while(|letter| matches!(letter, '-' | ' ' | '\'' | '"' | '\\'));
        let start = self.at;
        self.skip_while(|letter| letter.is_alphanumeric() || letter == '_');
        let end_mark = self.letters[start..self.at].iter().collect();
        self.here_documents.push(end_mark);
        if matches!(self.peek(), Some('\'' | '"')) {
            self.at += 1;
        }
    }

    fn skip_here_documents(&mut self) {
        for end_mark in std::mem::take(&mut self.here_documents) {
            while self.peek().is_some() {
                let start = self.at;
                self.skip_while(|letter| letter != '\n');
                let line: String = self.letters[start..self.at].iter().collect();
                self.at = (self.at + 1).min(self.letters.len());
                if line.trim() == end_mark {
                    break;
                }
            }
        }
    }
}

/// The text after one of these options, e.g. what `cmd /c` runs.
pub fn after(words: &[String], options: &[&str]) -> Option<String> {
    let is_option = |word: &String| options.contains(&word.to_lowercase().as_str());
    let at = words.iter().position(is_option)?;
    if let [one] = &words[at + 1..] {
        return Some(one.clone());
    }
    let quoted = |word: &String| match word.contains(' ') || word.is_empty() {
        true => format!("\"{word}\""),
        false => word.clone(),
    };
    Some(
        words[at + 1..]
            .iter()
            .map(quoted)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// Options of `start` and `Start-Process` that are followed by a value.
const WITH_VALUE: &[&str] = &[
    "-workingdirectory",
    "-windowstyle",
    "-verb",
    "-redirectstandardoutput",
    "-redirectstandarderror",
];
const ALONE: &[&str] = &[
    "-filepath",
    "-argumentlist",
    "-args",
    "-passthru",
    "-wait",
    "-nonewwindow",
    "-path",
    "/b",
    "/wait",
    "/min",
    "/max",
    "//b",
];

/// What `start` or `Start-Process` opens, with its arguments.
pub fn opened(words: &[String]) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let option = word.to_lowercase();
        let is_empty_title = word.is_empty() && result.is_empty(); // start "" game.exe
        if WITH_VALUE.contains(&option.as_str()) {
            words.next();
        } else if !ALONE.contains(&option.as_str()) && !is_empty_title {
            // -ArgumentList a,b
            let pieces = word.split(',').filter(|piece| !piece.is_empty());
            result.extend(pieces.map(String::from));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, bash: bool) -> Vec<String> {
        let commands = commands(text, bash);
        commands.into_iter().map(|words| words.join("|")).collect()
    }

    fn list(text: &str) -> Vec<String> {
        text.split(' ').map(String::from).collect()
    }

    #[test]
    fn bash() {
        assert_eq!(
            read("cd game && ./a.exe --x 2>&1 | head -3; b &", true),
            ["cd|game", "./a.exe|--x|2|1", "head|-3", "b"]
        );
        let quotes = r#""C:/My Games/Godot.exe" --path "a b" # godot"#;
        assert_eq!(read(quotes, true), ["C:/My Games/Godot.exe|--path|a b"]);
        let backslashes = r"C:\\games\\a.exe my\ file C:\games";
        assert_eq!(
            read(backslashes, true),
            [r"C:\games\a.exe|my file|C:\games"]
        );
        assert_eq!(read("a \\\n b", true), ["a|b"], "the line goes on");
        let here_document = "cat > a.md <<'EOF'\ngodot --path .\nEOF\necho done";
        assert_eq!(
            read(here_document, true),
            ["cat|a.md", "echo|done"],
            "text is no command"
        );
    }

    #[test]
    fn powershell() {
        assert_eq!(
            read(r#"& "C:\games\a.exe" -x"#, false),
            [r"C:\games\a.exe|-x"]
        );
        assert_eq!(read("\"say `\"hi`\"\"", false), ["say \"hi\""]);
        let here_string = "git commit -m @'\ngodot.exe\n'@\nls";
        assert_eq!(
            read(here_string, false),
            ["git|commit|-m|\ngodot.exe", "ls"]
        );
    }

    #[test]
    fn what_never_ends() {
        assert_eq!(read("\"not closed", true), ["not closed"]);
        assert_eq!(read("cat <<EOF\ntext", true), ["cat"]);
        assert_eq!(read("@'\ntext", false), ["\ntext"]);
        assert_eq!(read("a \\", true), ["a|\\"]);
        for empty in ["", "  ", ";;&|", "# only a comment"] {
            assert!(
                read(empty, true).is_empty() && read(empty, false).is_empty(),
                "{empty:?}"
            );
        }
    }

    #[test]
    fn what_is_started_by_another_command() {
        let start = list("-FilePath a.exe -WindowStyle Hidden -ArgumentList --x,y -Wait");
        assert_eq!(opened(&start), ["a.exe", "--x", "y"]);
        assert_eq!(
            opened(&list(" game.exe")),
            ["game.exe"],
            "start \"\" game.exe"
        );
        let command = after(&list("/d /c start a.exe"), &["/c"]);
        assert_eq!(command.as_deref(), Some("start a.exe"));
        assert_eq!(after(&list("/d a.exe"), &["/c"]), None);
    }

    #[test]
    fn nonsense() {
        const PIECES: &[&str] = &[
            "a", "C:\\x", "\"", "'", "\\", "`", "<<", "<<<", "<<'E'", "E", "\nE\n", "@'", "'@",
            "@\"", "\n", " ", "&", "&&", "|", ";", ">", "2>&1", "&>", "#", "(", ")", "$", "é",
            "😀", "\0", "-", "_",
        ];
        let mut random = crate::nonsense::Random::new(10);
        for _ in 0..100_000 {
            let text = random.text(PIECES, 14);
            for bash in [true, false] {
                let found = commands(&text, bash);
                assert!(found.iter().all(|words| !words.is_empty()), "{text:?}");
                let letters: usize = found
                    .iter()
                    .flatten()
                    .map(|word| word.chars().count())
                    .sum();
                assert!(
                    letters <= text.chars().count(),
                    "nothing is made up: {text:?}"
                );
                for words in &found {
                    after(words, &["-", "a"]);
                    opened(words);
                }
            }
        }
    }
}
