//! ANSI reconstructed from the live grid, not a replay of shell commands.

use std::fmt::Write as _;

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use gentle_core::remote::protocol::{self, MAX_FRAME, TerminalAttached};

pub(super) fn fit<T: EventListener>(term: &Term<T>, id: &str, offset: u64) -> String {
    let mut history = if term.mode().contains(TermMode::ALT_SCREEN) {
        0
    } else {
        term.history_size().min(1000)
    };
    let mut styled = true;
    loop {
        if let Some(snapshot) = ansi(term, history, styled) {
            let reply = TerminalAttached { offset, snapshot };
            if protocol::result(id, &reply).len() <= MAX_FRAME {
                return reply.snapshot;
            }
        }
        if history != 0 {
            history /= 2;
        } else {
            // At most 500 × 300 base characters even if all are four bytes.
            styled = false;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Style {
    fg: Color,
    bg: Color,
    underline: Option<Color>,
    flags: Flags,
}

impl Style {
    const DEFAULT: Self = Self {
        fg: Color::Named(NamedColor::Foreground),
        bg: Color::Named(NamedColor::Background),
        underline: None,
        flags: Flags::empty(),
    };

    fn of(cell: &Cell) -> Self {
        Self {
            fg: cell.fg,
            bg: cell.bg,
            underline: cell.underline_color(),
            flags: cell.flags
                - (Flags::WRAPLINE
                    | Flags::WIDE_CHAR
                    | Flags::WIDE_CHAR_SPACER
                    | Flags::LEADING_WIDE_CHAR_SPACER),
        }
    }

    fn emit(self, out: &mut String) {
        out.push_str("\x1b[0");
        for (flag, code) in [
            (Flags::BOLD, ";1"),
            (Flags::DIM, ";2"),
            (Flags::ITALIC, ";3"),
            (Flags::UNDERLINE, ";4"),
            (Flags::DOUBLE_UNDERLINE, ";4:2"),
            (Flags::UNDERCURL, ";4:3"),
            (Flags::DOTTED_UNDERLINE, ";4:4"),
            (Flags::DASHED_UNDERLINE, ";4:5"),
            (Flags::INVERSE, ";7"),
            (Flags::HIDDEN, ";8"),
            (Flags::STRIKEOUT, ";9"),
        ] {
            if self.flags.contains(flag) {
                out.push_str(code);
            }
        }
        color(out, 38, self.fg);
        color(out, 48, self.bg);
        if let Some(underline) = self.underline {
            color(out, 58, underline);
        }
        out.push('m');
    }
}

fn color(out: &mut String, plane: u8, color: Color) {
    match color {
        Color::Named(named) if (named as u16) < 16 => {
            let index = named as u8;
            if plane == 58 {
                let _ = write!(out, ";58;5;{index}");
            } else {
                let code = plane - 8 + index % 8 + if index >= 8 { 60 } else { 0 };
                let _ = write!(out, ";{code}");
            }
        }
        Color::Named(_) => {}
        Color::Indexed(index) => {
            let _ = write!(out, ";{plane};5;{index}");
        }
        Color::Spec(rgb) => {
            let _ = write!(out, ";{plane};2;{};{};{}", rgb.r, rgb.g, rgb.b);
        }
    }
}

fn ansi<T: EventListener>(term: &Term<T>, history: usize, styled: bool) -> Option<String> {
    let grid = term.grid();
    let modes = *term.mode();
    let mut out = String::new();
    if modes.contains(TermMode::ALT_SCREEN) {
        out.push_str("\x1b[?1049h");
    }
    // ED 2 can put even a blank screen into the destination's history.
    out.push_str("\x1b[H");
    let mut style = Style::DEFAULT;
    let mut previous_wrapped = false;
    let last_row = grid.screen_lines() as i32 - 1;
    // Reserve four bytes per base character plus room for escaped line
    // breaks, modes and the envelope. Use the rest for combining characters.
    let mut plain_extras =
        MAX_FRAME.saturating_sub(8192 + 4 * grid.screen_lines() * grid.columns());
    for row in -(history as i32)..=last_row {
        let line = &grid[Line(row)];
        let last = Column(grid.columns() - 1);
        let wraps = line[last].flags.contains(Flags::WRAPLINE);
        let mut end = grid.columns();
        if !wraps {
            while end > 0 {
                let cell = &line[Column(end - 1)];
                if cell.c == ' '
                    && cell.zerowidth().is_none()
                    && (!styled || Style::of(cell) == Style::DEFAULT)
                    && !cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                {
                    end -= 1;
                } else {
                    break;
                }
            }
        }
        if previous_wrapped && end == 0 {
            // A newline alone would cancel the pending wrap without painting
            // this blank row.
            end = 1;
        }
        previous_wrapped = wraps;
        for column in 0..end {
            let cell = &line[Column(column)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            if styled {
                let next = Style::of(cell);
                if next != style {
                    next.emit(&mut out);
                    style = next;
                }
            }
            out.push(if cell.c.is_control() { ' ' } else { cell.c });
            if let Some(extra) = cell.zerowidth() {
                for &c in extra {
                    let cost = c.len_utf8().max(2);
                    if !styled {
                        if cost > plain_extras {
                            break;
                        }
                        plain_extras -= cost;
                    }
                    out.push(c);
                    if out.len() > MAX_FRAME {
                        return None;
                    }
                }
            }
            if out.len() > MAX_FRAME {
                return None;
            }
        }
        if !wraps && row != last_row {
            if style != Style::DEFAULT {
                style = Style::DEFAULT;
                style.emit(&mut out);
            }
            out.push_str("\r\n");
        }
    }
    let cursor = &grid.cursor;
    let line = &grid[cursor.point.line];
    // Past the last column the next character wraps; positioning the
    // cursor would cancel that, so paint the last cell again instead.
    let rewrite = cursor.input_needs_wrap.then(|| {
        let mut column = cursor.point.column;
        if line[column].flags.contains(Flags::WIDE_CHAR_SPACER) && column.0 > 0 {
            column -= 1;
        }
        column
    });
    let column = rewrite.unwrap_or(cursor.point.column);
    let _ = write!(out, "\x1b[{};{}H", cursor.point.line.0 + 1, column.0 + 1);
    if let Some(column) = rewrite {
        let cell = &line[column];
        if styled {
            Style::of(cell).emit(&mut out);
        }
        out.push(if cell.c.is_control() { ' ' } else { cell.c });
        if let Some(extra) = cell.zerowidth() {
            out.extend(extra);
        }
    }
    if styled {
        Style::of(&cursor.template).emit(&mut out);
    }
    for (flag, number) in [
        (TermMode::APP_CURSOR, 1),
        (TermMode::SHOW_CURSOR, 25),
        (TermMode::BRACKETED_PASTE, 2004),
        (TermMode::LINE_WRAP, 7),
    ] {
        let state = if modes.contains(flag) { 'h' } else { 'l' };
        let _ = write!(out, "\x1b[?{number}{state}");
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::terminal::TermDims;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::term::{Config, TermMode};
    use alacritty_terminal::vte::ansi::{Color, Processor, Rgb};

    fn terminal(columns: usize, lines: usize, bytes: &[u8]) -> Term<VoidListener> {
        let mut term = Term::new(
            Config::default(),
            &TermDims { columns, lines },
            VoidListener,
        );
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, bytes);
        term
    }

    #[test]
    fn snapshot_replays_scrollback_styled_wide_cells_and_cursor() {
        let original = terminal(12, 2, b"earlier\r\n\x1b[38;2;1;2;3;1m\xe7\x95\x8c\x1b[0m\r\nlast\x1b[1;4H\x1b[?1h\x1b[?25l\x1b[?2004h");
        let snapshot = fit(&original, "r", 23);
        let replay = terminal(12, 2, snapshot.as_bytes());
        assert_eq!(replay.history_size(), original.history_size());
        for row in -1..2 {
            for col in 0..12 {
                assert_eq!(
                    replay.grid()[Line(row)][Column(col)],
                    original.grid()[Line(row)][Column(col)]
                );
            }
        }
        assert_eq!(replay.grid().cursor.point, original.grid().cursor.point);
        assert_eq!(replay.mode(), original.mode());
    }

    #[test]
    fn snapshot_keeps_only_the_newest_thousand_history_lines() {
        let bytes = (0..1005)
            .map(|n| format!("row-{n:04}\r\n"))
            .collect::<String>();
        let original = terminal(12, 2, bytes.as_bytes());
        assert_eq!(original.history_size(), 1004);
        let snapshot = fit(&original, "r", 0);
        let replay = terminal(12, 2, snapshot.as_bytes());
        assert_eq!(replay.history_size(), 1000);
        assert!(!snapshot.contains("row-0003"));
        assert!(snapshot.contains("row-0004") && snapshot.contains("row-1004"));
    }

    #[test]
    fn alt_screen_snapshot_has_no_primary_history() {
        let original = terminal(12, 2, b"private\r\nprimary\r\nlast\x1b[?1049h\x1b[Halt");
        let snapshot = fit(&original, "r", 0);
        let replay = terminal(12, 2, snapshot.as_bytes());
        assert!(!snapshot.contains("private") && !snapshot.contains("primary"));
        assert!(replay.mode().contains(TermMode::ALT_SCREEN));
        assert_eq!(replay.grid()[Line(0)][Column(0)].c, 'a');
    }

    #[test]
    fn restored_snapshot_preserves_next_character_wrap() {
        for (bytes, last) in [("abcd", 'd'), ("ab界\u{301}", '界')] {
            let mut snapshot = fit(&terminal(4, 2, bytes.as_bytes()), "r", 4);
            snapshot.push('X');
            let replay = terminal(4, 2, snapshot.as_bytes());
            let original = terminal(4, 2, format!("{bytes}X").as_bytes());
            let column = Column(if last == 'd' { 3 } else { 2 });
            assert_eq!(
                replay.grid()[Line(0)][column],
                original.grid()[Line(0)][column]
            );
            assert_eq!(replay.grid()[Line(1)][Column(0)].c, 'X');
        }
    }

    #[test]
    fn frame_limit_first_halves_history_then_falls_back_to_unstyled_screen() {
        use gentle_core::remote::protocol::{self, MAX_FRAME, TerminalAttached};
        let mut term = terminal(500, 300, b"oldest\r\n");
        term.grid_mut().scroll_up(&(Line(0)..Line(300)), 300);
        for line in -(term.grid().history_size() as i32)..300 {
            for column in 0..500 {
                let cell = &mut term.grid_mut()[Line(line)][Column(column)];
                cell.c = if line < 0 { 'H' } else { 'V' };
                if line < 0 {
                    cell.fg = Color::Spec(Rgb {
                        r: (column % 2) as u8,
                        g: 125,
                        b: 150,
                    });
                }
            }
        }
        let id = "\0".repeat(256);
        let snapshot = fit(&term, &id, 9);
        let replay = terminal(500, 300, snapshot.as_bytes());
        let kept = replay.history_size();
        assert!(kept > 0 && kept < term.history_size());
        let first = Line(-(kept as i32));
        assert_eq!(
            replay.grid()[first][Column(1)],
            term.grid()[first][Column(1)]
        );
        assert_eq!(
            replay.grid()[Line(299)][Column(499)],
            term.grid()[Line(299)][Column(499)]
        );
        let mut attempted = term.history_size();
        while attempted > kept {
            attempted /= 2;
        }
        assert_eq!(kept, attempted, "history must be reduced by halves");
        assert!(
            protocol::result(
                &id,
                &TerminalAttached {
                    offset: 9,
                    snapshot
                }
            )
            .len()
                <= MAX_FRAME
        );
        for line in 0..300 {
            for column in 0..500 {
                let cell = &mut term.grid_mut()[Line(line)][Column(column)];
                cell.fg = Color::Spec(Rgb {
                    r: (column % 2) as u8,
                    g: 125,
                    b: 150,
                });
            }
        }
        let snapshot = fit(&term, &id, 9);
        assert!(!snapshot.contains("38;2"));
        assert_eq!(snapshot.matches('V').count(), 500 * 300);
        assert!(
            protocol::result(
                &id,
                &TerminalAttached {
                    offset: 9,
                    snapshot
                }
            )
            .len()
                <= MAX_FRAME
        );
    }
}
