//! A session's screen: every byte the program writes goes through a real terminal emulator (Alacritty's), which answers
//! what programs ask of a terminal, keeps the scrollback, and can be drawn again for whoever opens the session.

use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    grid::Dimensions,
    grid::Scroll,
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::{cell::{Cell, Flags}, Config, Term, TermMode},
    vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb},
};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub struct Size { pub cols: u16, pub rows: u16 }
impl Dimensions for Size {
    fn total_lines(&self) -> usize { self.rows as usize }
    fn screen_lines(&self) -> usize { self.rows as usize }
    fn columns(&self) -> usize { self.cols as usize }
}

#[derive(Default)]
struct Heard { out: Vec<u8>, replies: Vec<u8>, title: String, size: (u16, u16), light: bool }
#[derive(Clone)]
struct Ear(Arc<Mutex<Heard>>);
impl EventListener for Ear {
    fn send_event(&self, e: Event) {
        let mut h = self.0.lock().unwrap();
        match e {
            Event::PtyWrite(s) => h.replies.extend(s.as_bytes()),
            Event::Bell => h.out.push(7),
            Event::ClipboardStore(_, t) => { let s = format!("\x1b]52;c;{}\x07", crate::view::base64(t.as_bytes())); h.out.extend(s.as_bytes()) }
            Event::Title(t) => h.title = t,
            Event::ResetTitle => h.title.clear(),
            Event::ColorRequest(i, f) => {
                let dark = |a, b| if h.light { b } else { a };
                let v: u8 = match i { 257 => dark(0x1e, 0xfa), _ => dark(0xe4, 0x24) };
                let s = f(Rgb { r: v, g: v, b: v });
                h.replies.extend(s.as_bytes());
            }
            Event::TextAreaSizeRequest(f) => {
                let s = f(WindowSize { num_lines: h.size.1, num_cols: h.size.0, cell_width: 8, cell_height: 16 });
                h.replies.extend(s.as_bytes());
            }
            _ => {}
        }
    }
}

pub struct Screen { term: Term<Ear>, parser: Processor, limit: Limit, ear: Ear, pass: Filter, anchor: Option<Point>,
    /// The start of a character whose rest hasn't come. The parser isn't given half of one: it can lose what's after it.
    part: Vec<u8>,
    pub size: Size }

pub const HISTORY: usize = 5000;

impl Screen {
    pub fn new(size: Size, light: bool) -> Self {
        let ear = Ear(Arc::new(Mutex::new(Heard { size: (size.cols, size.rows), light, ..Default::default() })));
        let cfg = Config { scrolling_history: HISTORY, kitty_keyboard: true, ..Default::default() };
        Screen { term: Term::new(cfg, &size, ear.clone()), parser: Processor::new(), limit: Limit::default(), ear, pass: Filter::default(), anchor: None, part: vec![], size }
    }

    /// Take in what the program wrote. Gives (what the terminal answers it, what to pass to those watching).
    pub fn feed(&mut self, b: &[u8]) -> (Vec<u8>, Vec<u8>) {
        { self.ear.0.lock().unwrap().out.clear(); self.pass.notes.clear(); }
        let mut b = [&std::mem::take(&mut self.part)[..], b].concat();
        self.part = unfinished(&b).to_vec();
        b.truncate(b.len() - self.part.len());
        let b = &*self.limit.run(&b);
        self.parser.advance(&mut self.term, b);
        (std::mem::take(&mut self.ear.0.lock().unwrap().replies), self.pass.run(b))
    }

    /// What the program last wrote that's for the terminal it's seen in, not its screen: the bell, something copied, a
    /// notification or progress.
    pub fn heard(&mut self) -> Vec<u8> { let mut o = std::mem::take(&mut self.ear.0.lock().unwrap().out); o.append(&mut self.pass.notes); o }

    // ---- for a view of it (view.rs) ----

    pub fn scrolled(&self) -> usize { self.term.grid().display_offset() }
    pub fn scroll(&mut self, by: i32) { self.term.scroll_display(Scroll::Delta(by)) }
    pub fn bottom(&mut self) { self.term.scroll_display(Scroll::Bottom) }
    pub fn unselect(&mut self) { self.term.selection = None }
    pub fn selected(&self) -> Option<String> { self.term.selection.as_ref().filter(|s| !s.is_empty())?; self.term.selection_to_string().filter(|t| !t.is_empty()) }
    /// A selection begun (1 click: by the character, 2: by the word, 3: by the line), or drawn out to here (0).
    pub fn select(&mut self, x: u16, y: u16, clicks: u8) {
        let p = Point::new(Line(y as i32 - self.scrolled() as i32), Column(x as usize));
        if clicks == 0 {
            let Some(mut s) = self.term.selection.take() else { return };
            // Up to and with the character under the pointer, whichever way it's drawn.
            let back = self.anchor.is_some_and(|a| p < a);
            if s.ty == SelectionType::Simple { if let Some(a) = self.anchor { s = Selection::new(s.ty, a, if back { Side::Right } else { Side::Left }) } }
            s.update(p, if back { Side::Left } else { Side::Right });
            self.term.selection = Some(s);
        } else {
            self.anchor = Some(p);
            self.term.selection = Some(Selection::new([SelectionType::Simple, SelectionType::Semantic, SelectionType::Lines][clicks as usize - 1], p, Side::Left));
        }
    }
    pub fn takes_mouse(&self) -> bool { self.term.mode().intersects(TermMode::MOUSE_MODE) }
    pub fn all_motion(&self) -> bool { self.term.mode().contains(TermMode::MOUSE_MOTION) }
    /// A mouse event as the program asked to be told of it; none when it didn't ask for this one.
    pub fn mouse(&self, b: u16, x: u16, y: u16, up: bool) -> Option<Vec<u8>> {
        let m = self.term.mode();
        if !m.intersects(TermMode::MOUSE_MODE) || (b & 32 > 0 && !(m.contains(TermMode::MOUSE_MOTION) || (m.contains(TermMode::MOUSE_DRAG) && b & 3 != 3))) { return None }
        if m.contains(TermMode::SGR_MOUSE) { return Some(format!("\x1b[<{b};{};{}{}", x + 1, y + 1, if up { 'm' } else { 'M' }).into_bytes()) }
        if x > 222 || y > 222 { return None }
        Some(vec![0x1b, b'[', b'M', 32 + if up { (b & !3) | 3 } else { b } as u8, 33 + x as u8, 33 + y as u8])
    }
    /// The wheel in a full-screen program that doesn't take the mouse: arrow keys.
    pub fn wheel(&self, up: bool) -> Option<Vec<u8>> {
        self.term.mode().contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL).then(|| [0x1b, if self.app_cursor() { b'O' } else { b'[' }, if up { b'A' } else { b'B' }].repeat(3))
    }
    /// Where the cursor shows in the view, if it does.
    pub fn shown_cursor(&self) -> Option<(usize, usize)> { (self.term.mode().contains(TermMode::SHOW_CURSOR) && self.scrolled() == 0).then(|| self.cursor()) }
    /// The view's rows, each drawn from its start; what's selected on the colour `on`.
    pub fn rows(&mut self, cols: u16, rows: u16, on: &str) -> Vec<String> {
        self.settle(false);
        let sel = self.term.selection.as_ref().and_then(|s| s.to_range(&self.term));
        (0..rows).map(|y| {
            let mut o = String::new();
            if y >= self.size.rows { return o }
            let l = y as i32 - self.scrolled() as i32;
            match &sel {
                Some(r) if r.start.line.0 <= l && r.end.line.0 >= l => {
                    let mut pen = Pen::default();
                    for (x, c) in self.line(l).enumerate().take(cols as usize).filter(|(_, c)| !c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)) {
                        pen.to(c, &mut o);
                        if r.contains(Point::new(Line(l), Column(x))) { o.push_str(&format!("\x1b[27;48;2;{on}m")); pen.sgr.clear() }
                        put(c, &mut o);
                    }
                    pen.close(&mut o);
                }
                _ if cols >= self.size.cols => self.paint(l, &mut Pen::default(), &mut o, false, false),
                _ => o = self.piece(y, 0, cols),
            }
            o
        }).collect()
    }
    /// Part of a row of the view, from column `a` to before `z`.
    pub fn piece(&self, y: u16, a: u16, z: u16) -> String {
        let mut o = String::new();
        if y >= self.size.rows { return o }
        let mut pen = Pen::default();
        for (x, c) in self.line(y as i32 - self.scrolled() as i32).enumerate().take(z.min(self.size.cols) as usize).skip(a as usize) {
            if c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) { if x == a as usize { o.push(' ') } continue }
            if c.flags.contains(Flags::WIDE_CHAR) && x + 1 >= z as usize { break }
            pen.to(c, &mut o);
            put(c, &mut o);
        }
        pen.close(&mut o);
        o
    }

    /// A program that began a synchronized update and didn't end it: shown after a moment all the same.
    pub fn settle(&mut self, force: bool) {
        let due = self.parser.sync_timeout().sync_timeout().is_some_and(|t| force || t <= std::time::Instant::now());
        if due { self.parser.stop_sync(&mut self.term) }
    }

    pub fn resize(&mut self, size: Size) {
        self.settle(true);
        self.pass.region = None;
        self.size = size;
        self.ear.0.lock().unwrap().size = (size.cols, size.rows);
        self.term.resize(size);
    }

    pub fn title(&self) -> String { self.ear.0.lock().unwrap().title.clone() }
    pub fn pastes(&self) -> bool { self.term.mode().contains(TermMode::BRACKETED_PASTE) }
    pub fn app_cursor(&self) -> bool { self.term.mode().contains(TermMode::APP_CURSOR) }

    fn line(&self, l: i32) -> impl Iterator<Item = &Cell> {
        let row = &self.term.grid()[Line(l)];
        (0..self.size.cols as usize).map(move |c| &row[Column(c)])
    }

    /// The screen as plain text, with up to `history` lines above it.
    pub fn text(&mut self, history: usize) -> String { self.plain(history, false) }
    /// The same, with a line that went over the edge whole again.
    pub fn whole(&mut self) -> String { self.plain(0, true) }

    fn plain(&mut self, history: usize, join: bool) -> String {
        self.settle(true);
        let up = history.min(self.term.grid().history_size()) as i32;
        let mut out = vec![];
        for l in -up..self.size.rows as i32 {
            let mut s = if join && l > -up && self.line(l - 1).last().is_some_and(|c| c.flags.contains(Flags::WRAPLINE)) { out.pop().unwrap_or_default() } else { String::new() };
            for c in self.line(l).filter(|c| !c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)) {
                // A tab is in the first of the cells it goes over.
                s.push(if c.c == '\t' { ' ' } else { c.c });
                s.extend(c.zerowidth().into_iter().flatten());
            }
            out.push(s.trim_end().to_string());
        }
        while out.last().is_some_and(|l| l.is_empty()) { out.pop(); }
        out.join("\n")
    }

    pub fn cursor(&self) -> (usize, usize) { let p = self.term.grid().cursor.point; (p.column.0, p.line.0.max(0) as usize) }

    /// The screen (and `history` lines above) with its colours, a line of it per line.
    pub fn lines(&mut self, history: usize) -> String {
        self.settle(true);
        let up = history.min(self.term.grid().history_size()) as i32;
        let mut out = vec![];
        for l in -up..self.size.rows as i32 {
            let mut o = String::new();
            self.paint(l, &mut Pen::default(), &mut o, false, false);
            out.push(o);
        }
        out.join("\n")
    }

    /// One line's cells. `all` also writes the blank ones at its end; `one` at least the first.
    fn paint(&self, l: i32, pen: &mut Pen, o: &mut String, all: bool, one: bool) {
        let cells: Vec<&Cell> = self.line(l).collect();
        let used = if all { cells.len() } else { cells.iter().rposition(|c| c.c != ' ' || c.bg != Color::Named(NamedColor::Background) || c.flags.intersects(Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT)).map_or(0, |i| i + 1).max(one as usize) };
        for c in &cells[..used] {
            if c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) { continue }
            pen.to(c, o);
            put(c, o);
        }
        pen.close(o);
    }

    /// Everything a terminal needs to show this session as it is now: scrollback, screen, cursor and modes. `wipe` also
    /// clears the scrollback it had (a browser's terminal, not your own terminal window).
    pub fn draw(&mut self, history: usize, wipe: bool) -> Vec<u8> {
        self.settle(true);
        let alt = self.term.mode().contains(TermMode::ALT_SCREEN);
        let mut o = String::from("\x1b[?2026h");
        o.push_str(RESET);
        o.push_str("\x1b[H\x1b[2J");
        if wipe { o.push_str("\x1b[3J") }
        if alt { o.push_str("\x1b[?1049h\x1b[H\x1b[2J") }
        self.body(if alt { 0 } else { history }, false, &mut o);
        o.push_str("\x1b[?2026l");
        o.into_bytes()
    }

    /// The whole of it, for the keeper's next version: fed to a new screen of the same size, it goes on from there as this
    /// one would have. Both screens when a full-screen program is on, lines that wrapped still one line, and what had come
    /// of an unfinished sequence or character.
    pub fn carry(&mut self) -> Vec<u8> {
        self.settle(true);
        let mut o = String::new();
        if self.term.mode().contains(TermMode::ALT_SCREEN) {
            let mut full = String::from("\x1b[H\x1b[2J");
            self.body(0, true, &mut full);
            self.term.swap_alt();
            self.body(HISTORY, true, &mut o);
            // Looking at the one under it emptied it: put back, in case this version stays.
            self.term.swap_alt();
            self.parser.advance(&mut self.term, format!("{PLAIN}{full}").as_bytes());
            self.parser.advance(&mut self.term, &self.pass.held);
            o.push_str("\x1b[?1049h");
            o.push_str(PLAIN);
            o.push_str(&full);
        } else { self.body(HISTORY, true, &mut o) }
        let mut o = o.into_bytes();
        o.extend(&self.pass.held);
        o.extend(&self.part);
        o
    }

    pub fn modes(&self) -> String { self.keys(false) }

    /// How keys are sent, and the look of the cursor.
    fn keys(&self, exact: bool) -> String {
        let m = *self.term.mode();
        let mut o = String::new();
        for (bit, code) in [(TermMode::APP_CURSOR, "?1"), (TermMode::FOCUS_IN_OUT, "?1004"), (TermMode::BRACKETED_PASTE, "?2004")] {
            if m.contains(bit) { o.push_str(&format!("\x1b[{code}h")) }
        }
        if m.contains(TermMode::APP_KEYPAD) { o.push_str("\x1b=") }
        let kitty = [(TermMode::DISAMBIGUATE_ESC_CODES, 1), (TermMode::REPORT_EVENT_TYPES, 2), (TermMode::REPORT_ALTERNATE_KEYS, 4), (TermMode::REPORT_ALL_KEYS_AS_ESC, 8), (TermMode::REPORT_ASSOCIATED_TEXT, 16)]
            .iter().filter(|(b, _)| m.contains(*b)).map(|(_, v)| v).sum::<u8>();
        if kitty > 0 { o.push_str(&if exact { format!("\x1b[>{kitty}u") } else { format!("\x1b[={kitty};1u") }) }
        let st = self.term.cursor_style();
        let shape = match st.shape { CursorShape::Underline => 4, CursorShape::Beam => 6, _ => 2 } - st.blinking as u8;
        o.push_str(&format!("\x1b[{shape} q"));
        o
    }

    fn body(&self, history: usize, exact: bool, o: &mut String) {
        let m = *self.term.mode();
        let g = self.term.grid();
        let up = history.min(g.history_size()) as i32;
        let mut pen = Pen::default();
        let at = |c: &alacritty_terminal::grid::Cursor<Cell>, pen: &mut Pen, o: &mut String| {
            let mut x = c.point.column.0;
            // At the right edge, about to wrap: its last character again gives the same.
            let edge = exact && c.input_needs_wrap;
            let cells: Vec<&Cell> = self.line(c.point.line.0).collect();
            if edge && cells[x].flags.contains(Flags::WIDE_CHAR_SPACER) && x > 0 { x -= 1 }
            o.push_str(&format!("\x1b[{};{}H", c.point.line.0 + 1, x + 1));
            if edge { pen.to(cells[x], o); put(cells[x], o) }
            // The colours text is written in next, as the program left them.
            pen.to(&c.template, o);
        };
        if exact {
            // Before the text, which goes over what this writes.
            at(&g.saved_cursor, &mut pen, o);
            pen.close(o);
            pen.to(&g.saved_cursor.template, o);
            o.push_str("\x1b7\x1b[0m\x1b[2K\x1b[H");
            pen = Pen::default();
        }
        let mut joined = false;
        for l in -up..self.size.rows as i32 {
            if l > -up && !joined { o.push_str("\r\n") }
            let wraps = exact && l + 1 < self.size.rows as i32 && self.line(l).last().is_some_and(|c| c.flags.contains(Flags::WRAPLINE));
            self.paint(l, &mut pen, o, wraps, joined);
            joined = wraps;
        }
        if let Some(r) = &self.pass.region { o.push_str(r) }
        if !exact {
            at(&g.saved_cursor, &mut pen, o);
            o.push_str("\x1b7");
        }
        at(&g.cursor, &mut pen, o);
        for (bit, code) in [(TermMode::MOUSE_REPORT_CLICK, "?1000"), (TermMode::MOUSE_DRAG, "?1002"), (TermMode::MOUSE_MOTION, "?1003"), (TermMode::SGR_MOUSE, "?1006"), (TermMode::INSERT, "4")] {
            if m.contains(bit) { o.push_str(&format!("\x1b[{code}h")) }
        }
        if !m.contains(TermMode::LINE_WRAP) { o.push_str("\x1b[?7l") }
        o.push_str(&self.keys(exact));
        if !m.contains(TermMode::SHOW_CURSOR) { o.push_str("\x1b[?25l") }
        let title: String = self.title().chars().filter(|c| !c.is_control()).collect();
        if !title.is_empty() { o.push_str(&format!("\x1b]2;{title}\x07")) }
    }

    /// The program is gone: give the terminal back its plain state, keeping what it last showed.
    pub fn after_exit(&mut self) -> Vec<u8> {
        self.part.clear();
        self.settle(true);
        let mut o = String::new();
        if self.term.mode().contains(TermMode::ALT_SCREEN) {
            let last = self.text(0).replace('\n', "\r\n");
            // (Setting everything back moves the cursor to the top.)
            o.push_str(&format!("\x1b[?1049l\x1b7{RESET}\x1b8\x1b[0m\r\n"));
            o.push_str(&last);
        } else {
            // Under the last line it drew, wherever it left the cursor.
            let used = self.text(0).lines().count().clamp(1, self.size.rows as usize);
            o.push_str(&format!("{RESET}\x1b[{used};1H\r\n"));
        }
        self.pass = Filter::default();
        o.into_bytes()
    }
}

/// Every mode a program may have switched on, off again.
pub const RESET: &str = "\x1b[0m\x1b[?1049l\x1b[r\x1b[?1l\x1b>\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1004l\x1b[?2004l\x1b[=0;1u\x1b[0 q\x1b[?25h\x1b[?7h";

/// What gets in the way of drawing, off: wrapping on, no insert mode, the whole screen scrolls.
const PLAIN: &str = "\x1b[0m\x1b[?7h\x1b[4l\x1b[r";

fn put(c: &Cell, o: &mut String) {
    o.push(if c.c == '\t' || c.c.is_control() { ' ' } else { c.c });
    o.extend(c.zerowidth().into_iter().flatten());
}

#[derive(Default)]
struct Pen { sgr: String, link: Option<String> }
impl Pen {
    fn to(&mut self, c: &Cell, o: &mut String) {
        let link = c.hyperlink().map(|h| h.uri().chars().filter(|c| !c.is_control()).collect::<String>());
        if link != self.link {
            o.push_str(&format!("\x1b]8;;{}\x1b\\", link.as_deref().unwrap_or("")));
            self.link = link;
        }
        let mut s = String::from("0");
        for (f, n) in [(Flags::BOLD, "1"), (Flags::DIM, "2"), (Flags::ITALIC, "3"), (Flags::UNDERLINE, "4"), (Flags::DOUBLE_UNDERLINE, "4:2"), (Flags::UNDERCURL, "4:3"), (Flags::DOTTED_UNDERLINE, "4:4"), (Flags::DASHED_UNDERLINE, "4:5"), (Flags::INVERSE, "7"), (Flags::HIDDEN, "8"), (Flags::STRIKEOUT, "9")] {
            if c.flags.contains(f) { s.push(';'); s.push_str(n) }
        }
        colour(c.fg, 30, &mut s);
        colour(c.bg, 40, &mut s);
        if let Some(u) = c.underline_color() { colour(u, 50, &mut s) }
        if s != self.sgr { o.push_str(&format!("\x1b[{s}m")); self.sgr = s }
    }
    fn close(&mut self, o: &mut String) {
        if self.link.take().is_some() { o.push_str("\x1b]8;;\x1b\\") }
        o.push_str("\x1b[0m");
        self.sgr.clear();
    }
}

fn colour(c: Color, base: u16, s: &mut String) {
    match c {
        Color::Spec(r) => s.push_str(&format!(";{};2;{};{};{}", base + 8, r.r, r.g, r.b)),
        Color::Indexed(i) => s.push_str(&format!(";{};5;{i}", base + 8)),
        Color::Named(n) => {
            let n = n as u16;
            if n < 8 && base < 50 { s.push_str(&format!(";{}", base + n)) }
            else if n < 16 && base < 50 { s.push_str(&format!(";{}", base + 60 + n - 8)) }
            else if n < 16 { s.push_str(&format!(";58;5;{n}")) }
        }
    }
}

/// What the program writes, on its way to those watching, without the questions it asks its terminal: the session's own
/// screen has answered them, and a second answer would land in the program as typing. An escape sequence is passed on
/// only once it's whole, so someone who opens the session in the middle of one sees nothing odd.
#[derive(Default)]
pub struct Filter {
    held: Vec<u8>,
    /// The first half of one that may be a control character, and how many of those.
    half: usize,
    /// The part of the screen that scrolls, as it was last set.
    region: Option<String>,
    /// Notifications and progress (OSC 9, 99, 777), for a view that draws the screen itself.
    notes: Vec<u8>,
}
impl Filter {
    pub fn run(&mut self, b: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if self.held.is_empty() {
                let n = b[i..].iter().position(|&c| c == 0x1b).unwrap_or(b.len() - i);
                out.extend(&b[i..i + n]);
                i += n;
                if i < b.len() { self.held.push(0x1b); i += 1 }
                continue;
            }
            let c = b[i];
            let string = self.held.len() > 1 && b"]P_^X".contains(&self.held[1]);
            // After the ESC other control characters are done at once, and what can't follow one is nothing.
            if self.held.len() == 1 && (c < 0x20 && !matches!(c, 0x18 | 0x1a) || c >= 0x7f) {
                if c < 0x20 && c != 0x1b { out.push(c) }
                i += 1;
                continue;
            }
            // Another sequence begins, and what there is of this one does nothing.
            if c == 0x1b && self.held.len() > 1 && !string { out.extend(controls(&self.held)); self.held = vec![c]; i += 1; continue }
            // A string (a title and the like) is ended by any other sequence too: ended here, whatever comes of the next.
            if string && self.held.len() > 2 && self.held.ends_with(b"\x1b") && c != b'\\' {
                self.held.pop();
                if !asks(&self.held) { out.extend(&self.held); out.extend(b"\x1b\\") }
                self.held = vec![0x1b];
                continue;
            }
            self.held.push(c);
            i += 1;
            if whole(&self.held) {
                if self.held.ends_with(b"r") && self.held[1] == b'[' && self.held[2..].iter().all(|c| b"0123456789;r".contains(c)) {
                    self.region = (self.held.len() > 3).then(|| String::from_utf8_lossy(&self.held).to_string());
                } else if self.held == b"\x1bc" { self.region = None }
                if [&b"\x1b]9;"[..], b"\x1b]99;", b"\x1b]777;"].iter().any(|p| self.held.starts_with(p)) && clean_note(&self.held) { self.notes.extend(&self.held) }
                if !asks(&self.held) { out.extend(&self.held) } else if !b"]P_^X".contains(&self.held[1]) { out.extend(controls(&self.held)) }
                self.held.clear();
            } else if self.held.len() > 4 << 20 { out.append(&mut self.held) }
        }
        // Control characters of two bytes (U+0080 to U+009F) do nothing in the session's own screen, but in a browser's they
        // begin sequences. From what's passed on, as taking something out can put the halves of one together.
        if self.half > 0 || out.contains(&0xc2) {
            let from = std::mem::take(&mut out);
            out.resize(std::mem::take(&mut self.half), 0xc2);
            for c in from { if (0x80..0xa0).contains(&c) && out.last() == Some(&0xc2) { out.pop(); } else { out.push(c) } }
            while out.last() == Some(&0xc2) { out.pop(); self.half += 1 }
        }
        out
    }
}

/// A notification with nothing in it but text: anything more would be done by the terminal it's passed on to.
fn clean_note(s: &[u8]) -> bool {
    let s = s.strip_suffix(b"\x07").or(s.strip_suffix(b"\x1b\\")).unwrap_or(s);
    std::str::from_utf8(&s[1..]).is_ok_and(|s| !s.chars().any(|c| c.is_control()))
}

/// Ends an OSC (a title, a copied text) that goes on and on, which the terminal would keep in memory to its end.
#[derive(Default)]
struct Limit { esc: bool,
    /// How much of it there was, and whether it's text to copy.
    osc: Option<(usize, bool)> }
impl Limit {
    const COPIED: usize = 8 << 20;
    /// A title or a link, which can be kept many times over.
    const OTHER: usize = 4 << 10;
    fn run<'a>(&mut self, b: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        let mut out: Option<Vec<u8>> = None;
        let mut i = 0;
        while i < b.len() {
            if let Some((n, copied)) = &mut self.osc {
                let l = b[i..].iter().position(|c| matches!(c, 7 | 0x18 | 0x1a | 0x1b)).unwrap_or(b.len() - i);
                for (at, c) in b[i..i + l].iter().enumerate().take(3usize.saturating_sub(*n)) { *copied &= *c == b"52;"[*n + at] }
                let room = if *copied { Self::COPIED } else { Self::OTHER }.saturating_sub(*n).min(l);
                // Too much: what's over is left out, and its end still ends it.
                if room < l { out.get_or_insert_with(|| b[..i].to_vec()); }
                if let Some(o) = &mut out { o.extend(&b[i..i + room]) }
                *n += room;
                i += l;
                if i == b.len() { break }
                self.osc = None;
            } else if self.esc {
                // Other control characters in between are done at once, and change nothing here.
                self.esc = b[i] < 0x20 && !matches!(b[i], 0x18 | 0x1a) || b[i] >= 0x7f;
                if b[i] == b']' { self.osc = Some((0, true)) }
                if let Some(o) = &mut out { o.push(b[i]) }
                i += 1;
                continue;
            }
            let l = b[i..].iter().position(|c| *c == 0x1b).map_or(b.len() - i, |p| p + 1);
            self.esc = b[i + l - 1] == 0x1b;
            if let Some(o) = &mut out { o.extend(&b[i..i + l]) }
            i += l;
        }
        out.map_or(b.into(), Into::into)
    }
}

/// The start of a UTF-8 character at the end of these bytes, when the rest of it is missing.
fn unfinished(b: &[u8]) -> &[u8] {
    for i in (b.len().saturating_sub(3)..b.len()).rev() {
        let n = match b[i] { 0xc2..=0xdf => 2, 0xe0..=0xef => 3, 0xf0..=0xf4 => 4, 0x80..=0xbf => continue, _ => return &[] };
        return if b.len() - i < n { &b[i..] } else { &[] };
    }
    &[]
}

fn whole(s: &[u8]) -> bool {
    let last = *s.last().unwrap();
    match s.get(1) {
        None => false,
        Some(b'[') => s.len() > 2 && ((0x40..=0x7e).contains(&last) || matches!(last, 0x18 | 0x1a)),
        // OSC, DCS, APC, PM, SOS: up to BEL (OSC) or ESC \.
        Some(b']' | b'P' | b'_' | b'^' | b'X') if s.len() > 2 && matches!(last, 0x18 | 0x1a) => true,
        Some(b']') => last == 7 || s.ends_with(b"\x1b\\"),
        Some(b'P' | b'_' | b'^' | b'X') => s.len() > 3 && s.ends_with(b"\x1b\\"),
        Some(0x20..=0x2f) => (0x30..=0x7e).contains(&last) || matches!(last, 0x18 | 0x1a),
        Some(_) => true,
    }
}

/// The control characters in a sequence that isn't passed on, which are done all the same.
fn controls(s: &[u8]) -> impl Iterator<Item = u8> + '_ { s.iter().copied().filter(|c| *c < 0x20 && !matches!(c, 0x18 | 0x1a | 0x1b)) }

fn asks(s: &[u8]) -> bool {
    // As a terminal reads it, which passes over what doesn't belong in one.
    let body: Vec<u8> = s[2.min(s.len())..].iter().copied().filter(|c| (0x20..0x7f).contains(c)).collect();
    let body = &body[..];
    if body.is_empty() || s[1] == b'[' && matches!(s.last(), Some(0x18 | 0x1a)) { return false }
    match s[1] {
        b'[' => {
            let (p, f) = body.split_at(body.len() - 1);
            match f[0] {
                b'c' => true,
                b'n' => !p.starts_with(b">"),
                b'q' => p.starts_with(b">"),
                b'u' => p.starts_with(b"?"),
                b'p' => p.ends_with(b"$"),
                b't' => { let p = &p[p.iter().take_while(|c| **c == b'0').count()..]; [&b"11"[..], b"13", b"14", b"15", b"16", b"18", b"19", b"20", b"21"].iter().any(|x| p == *x || p.starts_with(&[x, &b";"[..]].concat())) }
                _ => false,
            }
        }
        b']' => {
            let t = String::from_utf8_lossy(body);
            let mut p = t.trim_end_matches('\\').split(';');
            // Several can be set and asked for in one.
            p.next().and_then(|n| n.parse::<u16>().ok()).is_some_and(|n| matches!(n, 4 | 5 | 10..=19 | 52)) && p.any(|x| x == "?")
        }
        b'P' => { let body = &body[body.iter().take_while(|c| c.is_ascii_digit() || **c == b';').count()..]; body.starts_with(b"+q") || body.starts_with(b"$q") }
        b'_' => body.starts_with(b"G") && body.windows(3).any(|w| w == b"a=q"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sc(c: u16, r: u16) -> Screen { Screen::new(Size { cols: c, rows: r }, false) }

    #[test]
    fn odd_sequences_are_no_way_around() {
        let through = |b: &[u8]| { let mut f = Filter::default(); String::from_utf8_lossy(&f.run(b)).to_string() };
        for q in ["\x1b\0[6n", "\x1b\x1b[6n", "\x1b[1\x1b[6n", "\x1bPq\x1b[c", "\x1b]11;?\x18", "\x1b]11;?\x07", "\x1bXa\x1b[6n", "\x1b[\x1b[>0q6n", "\x1b]0;a\x1b\x1b[6n", "\x1b\x7f[6n", "\x1bæ[6n", "\x1b[\n>0q", "\x1b]10;?;red\x07", "\x1b]011;?\x07", "\x1b[1\x1a\x1b[6n", "\u{9b}6n", "\x1bP0$q[c\x1b\\"] { let o = through(q.as_bytes()); assert!(!o.contains("[6n") && !o.contains("[c") && !o.contains("11;?") && !o.contains("0q") && !o.contains("10;"), "{q:?} {o:?}"); }
        assert!(through(b"\x1bPq\x1b[c text").ends_with("\x1b\\ text"));
        assert_eq!(through(b"\x1b[1\n\x1b[mx"), "\n\x1b[mx");
        let mut f = Filter::default();
        assert_eq!([&b"a\xc2"[..], b"\x9bb\xc2", b"\xa3c"].iter().flat_map(|b| f.run(b)).collect::<Vec<_>>(), "ab£c".as_bytes());
        for q in [&b"\xc2\xc2\x9b\x9b6n"[..], b"\xc2\x1b[6n\x9b6n", b"\x1b]0;\xc2\xc2\x9b\x9b6n\x07", b"\xc2\xc2\xc2\x9b\x9b\x9b6n"] {
            for n in 0..=q.len() { let mut f = Filter::default(); let o = [f.run(&q[..n]), f.run(&q[n..])].concat(); assert!(!o.windows(2).any(|w| w[0] == 0xc2 && (0x80..0xa0).contains(&w[1])), "{o:x?}") }
        }
        let mut s = sc(20, 3);
        s.feed("\x1b]8;;http://a/\u{9b}6n\x1b\\link\x1b]8;;\x1b\\".as_bytes());
        assert!(!s.lines(0).contains('\u{9b}'));
        for start in [&b"\x1b\0]52;c;"[..], b"\x1b\x7f]52;c;", b"\x1b]52;c;"] {
        let mut l = Limit::default();
        let mut n = 0;
        for b in [start].into_iter().chain(std::iter::repeat_n(&[b'x'; 1 << 16][..], 300)) { n += l.run(b).len() }
        assert!((8 << 20..9 << 20).contains(&n), "{n}");
        assert_eq!(&*l.run(b"x\x07after"), b"\x07after");
        }
    }
    #[test]
    fn a_long_link_or_title_isnt_kept_over_and_over() {
        let mut s = sc(40, 6);
        s.feed(format!("\x1b]8;;http://a/{}\x1b\\{}\x1b]8;;\x1b\\end", "x".repeat(1 << 20), "line\r\n".repeat(400)).as_bytes());
        assert!(s.lines(500).len() < 3 << 20);
        assert!(s.text(0).ends_with("end"));
    }

    #[test]
    fn no_letter_is_lost_wherever_it_is_cut() {
        let t = "går på båt, £5 é à la то к то 世界 e\u{301} 🎉 ─│┌ ü ö";
        let mut whole = sc(80, 3);
        whole.feed(t.as_bytes());
        assert!(whole.text(0).starts_with("går på båt"));
        for step in 1..8 {
            let (mut s, mut seen) = (sc(80, 3), vec![]);
            for (i, c) in t.as_bytes().chunks(step).enumerate() {
                seen.extend(s.feed(c).1);
                // Over an upgrade too, now and then.
                if i % 5 == 4 { let mut n = sc(80, 3); n.feed(&s.carry()); s = n }
            }
            assert_eq!(s.text(0), whole.text(0), "{step}");
            assert_eq!(String::from_utf8_lossy(&seen), t);
        }
    }

    #[test]
    fn a_tab_is_drawn_as_it_is_read() {
        let (mut a, mut b) = (sc(40, 6), sc(40, 6));
        a.feed(b"a\tb\r\n\tc\t");
        b.feed(&a.draw(1000, true));
        assert_eq!(a.text(0), "a       b\n        c");
        assert_eq!(a.text(0), b.text(0));
    }

    #[test]
    fn drawing_it_again_gives_the_same_screen() {
        let mut a = sc(40, 6);
        a.feed("one\r\ntwo \x1b[1;31mred\x1b[0m \x1b[48;5;24mblue ground\x1b[0m\r\n世界 e\u{301}\r\n\x1b[38;2;1;2;3mrgb\x1b[4:3mcurly\x1b[0m".as_bytes());
        for i in 0..20 { a.feed(format!("\r\nline {i}").as_bytes()); }
        a.feed(b"\x1b[3;5H\x1b[?2004h\x1b[?1h\x1b[>1u\x1b[?25l");
        let mut b = sc(40, 6);
        b.feed(&a.draw(1000, true));
        assert_eq!(a.text(1000), b.text(1000));
        assert_eq!(a.term.grid().cursor.point, b.term.grid().cursor.point);
        assert_eq!(a.term.mode(), b.term.mode());
        for l in -10..6 { for (x, y) in a.line(l).zip(b.line(l)) { assert_eq!((x.c, x.fg, x.bg), (y.c, y.fg, y.bg)); assert_eq!(x.flags - Flags::WRAPLINE, y.flags - Flags::WRAPLINE) } }
        // And so does a full-screen program.
        a.feed(b"\x1b[?1049h\x1b[2J\x1b[2;2Hfull \x1b[7mscreen");
        b.feed(&a.draw(1000, true));
        assert_eq!(a.text(0), b.text(0));
        assert_eq!(a.term.mode(), b.term.mode());
    }

    fn same(a: &mut Screen, b: &mut Screen, at: &str) {
        assert_eq!(a.text(9999), b.text(9999), "{at}");
        let (g, h) = (a.term.grid(), b.term.grid());
        assert_eq!((g.cursor.point, g.cursor.input_needs_wrap, g.saved_cursor.point, g.history_size()), (h.cursor.point, h.cursor.input_needs_wrap, h.saved_cursor.point, h.history_size()), "{at}");
        assert_eq!((a.term.mode(), a.title()), (b.term.mode(), b.title()), "{at}");
        for l in -(g.history_size() as i32)..a.size.rows as i32 { for (x, y) in a.line(l).zip(b.line(l)) { 
            // (The text colour of a blank shows nowhere.)
            let fg = |c: &Cell| (c.c != ' ' || !c.flags.is_empty()).then_some(c.fg);
            assert_eq!((x.c, fg(x), x.bg, x.flags), (y.c, fg(y), y.bg, y.flags), "{at}, line {l}") } }
    }

    #[test]
    fn carried_over_at_any_byte_it_goes_on_the_same() {
        let mut all = String::from("$ ls\r\n\x1b]2;a title\x07");
        for i in 0..9 { all.push_str(&format!("{i} a line long enough to wrap at the edge \x1b[3{}m世界 e\u{301}🦀 more\x1b[0m\r\n", i % 8)) }
        all.push_str("\x1b[?2004h\x1b[>1u12345678901234567890\x1b7\x1b[2;4r\x1b[3;2Hin the region\r\nmore\r\nmore\x1b[r\x1b8x\x1b[5;1H");
        all.push_str("\x1b[?1049h\x1b[2J\x1b[H\x1b[44mfull\x1b[0m\x1b[?25l\x1b[4;18Hedge世界\x1b[2;3r\x1b[3;1Ha\nb\nc\x1b[r\x1b[?1049l\x1b[?25h\r\n$ \x1b[4hins\x1b[4l\x1b[?7lno wrap at all here, really\x1b[?7h end\r\n");
        let all = all.as_bytes();
        for cut in 0..=all.len() {
            let (mut a, mut b, mut c) = (sc(20, 5), sc(20, 5), sc(20, 5));
            a.feed(&all[..cut]);
            c.feed(&all[..cut]);
            b.feed(&c.carry());
            same(&mut a, &mut b, &format!("at once, cut at {cut}"));
            for s in [&mut a, &mut b, &mut c] { s.feed(&all[cut..]); }
            same(&mut a, &mut b, &format!("the new one, cut at {cut}"));
            same(&mut a, &mut c, &format!("the old one, cut at {cut}"));
            for s in [&mut a, &mut b] { s.resize(Size { cols: 31, rows: 6 }) }
            assert_eq!(a.text(9999), b.text(9999), "in another size, cut at {cut}");
        }
    }

    #[test]
    fn questions_are_answered_here_and_not_passed_on() {
        let mut a = sc(80, 24);
        let (r, p) = a.feed(b"hi\x1b[c\x1b[6n\x1b]11;?\x07\x1b[?u\x1b[31mred\x1b]2;title\x07\x1b[?2026$p");
        assert!(!r.is_empty());
        assert!(String::from_utf8_lossy(&r).contains("]11;rgb:1e1e"));
        assert_eq!(p, b"hi\x1b[31mred\x1b]2;title\x07");
        assert_eq!(a.title(), "title");
        // Cut anywhere, the same comes out.
        let all = b"a\x1b[1;2Hb\x1b]8;;http://x\x1b\\c\x1b[5n\x1bP+q544e\x1b\\d\x1b(Be\x1b_Gi=1,a=q;AAAA\x1b\\f";
        for cut in 0..all.len() {
            let mut f = Filter::default();
            let mut o = f.run(&all[..cut]);
            o.extend(f.run(&all[cut..]));
            assert_eq!(o, b"a\x1b[1;2Hb\x1b]8;;http://x\x1b\\cd\x1b(Bef", "cut at {cut}");
        }
    }

    #[test]
    fn what_a_full_screen_program_last_showed_stays_when_its_gone() {
        let mut a = sc(30, 5);
        a.feed(b"$ run\r\n\x1b[?1049h\x1b[2J\x1b[Hlast words");
        let x = a.after_exit();
        a.feed(&x);
        assert!(a.text(100).contains("last words"));
        assert!(!a.term.mode().contains(TermMode::ALT_SCREEN));
    }
}
