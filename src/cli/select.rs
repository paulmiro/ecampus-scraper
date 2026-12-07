use anyhow::{Context, Result};
use colored::Colorize;
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, read};
use crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
    enable_raw_mode, size,
};
use crossterm::{execute, queue};
use std::io::{IsTerminal, Write, stdout};

#[derive(Debug, Clone)]
pub(crate) struct Choice {
    /// Identifies the choice, as its name can be changed
    pub(crate) key: u32,
    pub(crate) name: String,
    /// Shown dimmed after the name
    pub(crate) detail: String,
    pub(crate) selected: bool,
    /// Shown, but can neither be selected nor renamed
    pub(crate) present: bool,
}

/// Restores the terminal when the selection ends, also on errors.
struct Screen;

impl Screen {
    fn enter() -> Result<Screen> {
        enable_raw_mode().context("Could not set up the terminal")?;
        let screen = Screen;
        execute!(stdout(), EnterAlternateScreen, Hide).context("Could not set up the terminal")?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(stdout(), LeaveAlternateScreen, Show);
        let _ = disable_raw_mode();
    }
}

/// Lets the user pick some of `choices` and rename them. Returns `None` if cancelled.
/// `validate` gets the selected choices when confirming, and can refuse them with a message.
pub(crate) fn select(
    header: &str,
    mut choices: Vec<Choice>,
    validate: impl Fn(&[&Choice]) -> Result<(), String>,
) -> Result<Option<Vec<Choice>>> {
    if !std::io::stdin().is_terminal() || !stdout().is_terminal() {
        anyhow::bail!("Selecting needs an interactive terminal");
    }

    let screen = Screen::enter()?;
    let mut cursor: usize = 0;
    let mut offset: usize = 0;
    let mut message = String::new();
    let mut editor: Option<LineEditor> = None;
    let last = choices.len().saturating_sub(1);

    loop {
        draw(
            header,
            &choices,
            cursor,
            &mut offset,
            editor.as_ref(),
            &message,
        )?;

        let Event::Key(KeyEvent {
            code,
            modifiers,
            kind: KeyEventKind::Press,
            ..
        }) = read().context("Could not read from the terminal")?
        else {
            continue;
        };
        message.clear();

        if let Some(edit) = editor.as_mut() {
            match code {
                KeyCode::Enter => {
                    let name = edit.text();
                    let name = name.trim();
                    if let Some(choice) = choices.get_mut(cursor)
                        && !name.is_empty()
                    {
                        choice.name = name.to_string();
                    }
                    editor = None;
                }
                KeyCode::Esc => editor = None,
                _ => edit.handle(code, modifiers),
            }
            continue;
        }

        match code {
            KeyCode::Up | KeyCode::Char('k') => cursor = cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => cursor = cursor.saturating_add(1).min(last),
            KeyCode::Char(' ') => {
                if let Some(choice) = choices.get_mut(cursor)
                    && !choice.present
                {
                    choice.selected = !choice.selected;
                }
                cursor = cursor.saturating_add(1).min(last);
            }
            KeyCode::Char('r') => match choices.get(cursor) {
                Some(choice) if choice.present => {
                    message = "Courses that are present already cannot be renamed".to_string();
                }
                Some(choice) => editor = Some(LineEditor::new(&choice.name)),
                None => {}
            },
            KeyCode::Enter => {
                let selected: Vec<&Choice> = choices.iter().filter(|c| c.selected).collect();
                match validate(&selected) {
                    Ok(()) => break,
                    Err(error) => message = error,
                }
            }
            KeyCode::Char('c') if modifiers.contains(KeyModifiers::CONTROL) => {
                return Ok(None);
            }
            KeyCode::Esc | KeyCode::Char('q') => return Ok(None),
            _ => {}
        }
    }

    drop(screen);
    Ok(Some(choices.into_iter().filter(|c| c.selected).collect()))
}

/// A single line of text being edited, with a cursor counted in characters.
#[derive(Debug)]
struct LineEditor {
    text: Vec<char>,
    cursor: usize,
}

impl LineEditor {
    fn new(text: &str) -> LineEditor {
        let text: Vec<char> = text.chars().collect();
        let cursor = text.len();
        LineEditor { text, cursor }
    }

    fn text(&self) -> String {
        self.text.iter().collect()
    }

    fn handle(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        let word = modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match code {
            KeyCode::Left if word => self.cursor = self.word_start(),
            KeyCode::Right if word => self.cursor = self.word_end(),
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = self.cursor.saturating_add(1).min(self.text.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            // terminals send ctrl+backspace as backspace with control, ctrl+h or ctrl+w
            KeyCode::Backspace if word => self.delete(self.word_start(), self.cursor),
            KeyCode::Char('h' | 'w') if modifiers.contains(KeyModifiers::CONTROL) => {
                self.delete(self.word_start(), self.cursor);
            }
            KeyCode::Backspace => self.delete(self.cursor.saturating_sub(1), self.cursor),
            KeyCode::Delete if word => self.delete(self.cursor, self.word_end()),
            KeyCode::Delete => self.delete(self.cursor, self.cursor.saturating_add(1)),
            KeyCode::Char(c) if !modifiers.contains(KeyModifiers::CONTROL) => {
                self.text.insert(self.cursor, c);
                self.cursor = self.cursor.saturating_add(1);
            }
            _ => {}
        }
    }

    fn is_word(&self, index: usize) -> bool {
        self.text.get(index).is_some_and(|c| c.is_alphanumeric())
    }

    /// The start of the word before the cursor.
    fn word_start(&self) -> usize {
        let mut index = self.cursor;
        while index > 0 && !self.is_word(index.saturating_sub(1)) {
            index = index.saturating_sub(1);
        }
        while index > 0 && self.is_word(index.saturating_sub(1)) {
            index = index.saturating_sub(1);
        }
        index
    }

    /// The end of the word after the cursor.
    fn word_end(&self) -> usize {
        let mut index = self.cursor;
        while index < self.text.len() && !self.is_word(index) {
            index = index.saturating_add(1);
        }
        while index < self.text.len() && self.is_word(index) {
            index = index.saturating_add(1);
        }
        index
    }

    fn delete(&mut self, start: usize, end: usize) {
        let end = end.min(self.text.len());
        if start < end {
            self.text.drain(start..end);
            self.cursor = start;
        }
    }
}

fn draw(
    header: &str,
    choices: &[Choice],
    cursor: usize,
    offset: &mut usize,
    editor: Option<&LineEditor>,
    message: &str,
) -> Result<()> {
    let (width, height) = size().context("Could not get the terminal size")?;
    let width = usize::from(width);

    let help = if editor.is_some() {
        "enter save · esc cancel · ctrl+←/→ move by word · ctrl+backspace/delete delete word"
    } else {
        "↑/↓ move · space select · r rename · enter add selected · esc cancel"
    };
    let mut lines: Vec<String> = header.lines().map(|line| truncate(line, width)).collect();
    lines.push(truncate(help, width).dimmed().to_string());
    lines.push(String::new());

    // the list gets what is left between the header and the status line
    let rows = usize::from(height)
        .saturating_sub(lines.len())
        .saturating_sub(2)
        .max(1);
    if cursor < *offset {
        *offset = cursor;
    } else if cursor >= offset.saturating_add(rows) {
        *offset = cursor.saturating_add(1).saturating_sub(rows);
    }

    // where the terminal cursor goes while renaming
    let mut text_cursor = None;
    for (index, choice) in choices.iter().enumerate().skip(*offset).take(rows) {
        let current = index == cursor;
        let pointer = if current { ">" } else { " " };
        let check = match (choice.present, choice.selected) {
            (true, _) => "[o]".red(),
            (false, true) => "[x]".normal(),
            (false, false) => "[ ]".normal(),
        };

        let name = match editor.filter(|_| current) {
            Some(edit) => {
                let available = width.saturating_sub(7).max(1);
                // scroll the text so the cursor stays visible
                let start = edit.cursor.saturating_add(1).saturating_sub(available);
                let visible: String = edit.text.iter().skip(start).take(available).collect();
                let column = edit.cursor.saturating_sub(start).saturating_add(6);
                text_cursor = Some((
                    u16::try_from(column).unwrap_or(u16::MAX),
                    u16::try_from(lines.len()).unwrap_or(u16::MAX),
                ));
                lines.push(format!(
                    "{} {} {}",
                    pointer.cyan(),
                    check,
                    visible.underline()
                ));
                continue;
            }
            None => {
                let name_width = width
                    .saturating_sub(6)
                    .saturating_sub(choice.detail.chars().count())
                    .saturating_sub(2);
                truncate(&choice.name, name_width)
            }
        };
        let name = match (current, choice.selected) {
            (true, _) => name.bold().cyan(),
            (false, true) => name.green(),
            (false, false) => name.normal(),
        };
        lines.push(format!(
            "{} {} {}  {}",
            pointer.cyan(),
            check,
            name,
            choice.detail.dimmed()
        ));
    }

    lines.push(String::new());
    let selected = choices.iter().filter(|c| c.selected).count();
    lines.push(if message.is_empty() {
        format!("{} selected", selected).dimmed().to_string()
    } else {
        truncate(message, width).red().to_string()
    });

    let mut out = stdout();
    queue!(out, Hide, Clear(ClearType::All))?;
    for (row, line) in lines.iter().enumerate() {
        let row = u16::try_from(row).unwrap_or(u16::MAX);
        queue!(out, MoveTo(0, row))?;
        write!(out, "{}", line)?;
    }
    if let Some((column, row)) = text_cursor {
        queue!(out, MoveTo(column, row), Show)?;
    }
    out.flush().context("Could not write to the terminal")?;
    Ok(())
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut text: String = text.chars().take(width.saturating_sub(1)).collect();
    text.push('…');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(editor: &mut LineEditor, code: KeyCode, modifiers: KeyModifiers) {
        editor.handle(code, modifiers);
    }

    #[test]
    fn edits_by_word() {
        let mut editor = LineEditor::new("|2025 SoSe| Biopsychologie");
        let ctrl = KeyModifiers::CONTROL;

        press(&mut editor, KeyCode::Left, ctrl);
        assert_eq!(editor.cursor, 12);
        press(&mut editor, KeyCode::Left, ctrl);
        assert_eq!(editor.cursor, 6);
        press(&mut editor, KeyCode::Backspace, ctrl);
        assert_eq!(
            (editor.text().as_str(), editor.cursor),
            ("|SoSe| Biopsychologie", 1)
        );
        press(&mut editor, KeyCode::Delete, ctrl);
        assert_eq!(editor.text(), "|| Biopsychologie");
        press(&mut editor, KeyCode::Right, ctrl);
        assert_eq!(editor.cursor, 17);
        press(&mut editor, KeyCode::Char('w'), ctrl);
        assert_eq!(editor.text(), "|| ");
        press(&mut editor, KeyCode::Home, KeyModifiers::NONE);
        press(&mut editor, KeyCode::Delete, KeyModifiers::NONE);
        press(&mut editor, KeyCode::Char('Ä'), KeyModifiers::SHIFT);
        assert_eq!(editor.text(), "Ä| ");
        press(&mut editor, KeyCode::Backspace, KeyModifiers::NONE);
        press(&mut editor, KeyCode::Backspace, KeyModifiers::NONE);
        assert_eq!((editor.text().as_str(), editor.cursor), ("| ", 0));
    }
}
