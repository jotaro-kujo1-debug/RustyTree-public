#![no_std]

use nk_ntabi::NtStatus;
use nk_pod::Pod;

pub const CONSOLE_COLS: usize = 80;
pub const CONSOLE_ROWS: usize = 25;
pub const MAX_INPUT_EVENTS: usize = 128;

/// Windows `COORD` (4 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Coord {
    pub x: i16,
    pub y: i16,
}
unsafe impl Pod for Coord {}

/// Windows `CHAR_INFO` cell (4 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CharInfo {
    pub unicode_char: u16,
    pub attributes: u16,
}
unsafe impl Pod for CharInfo {}

/// Console control event types (`CTRL_*_EVENT`).
pub mod ctrl_event {
    pub const CTRL_C_EVENT: u32 = 0;
    pub const CTRL_BREAK_EVENT: u32 = 1;
    pub const CTRL_CLOSE_EVENT: u32 = 2;
}

/// Console input event (`KEY_EVENT` or `WINDOW_BUFFER_SIZE_EVENT`).
#[derive(Debug, Clone, Copy)]
pub enum ConsoleInputEvent {
    Key {
        key_down: bool,
        repeat_count: u16,
        virtual_key_code: u16,
        unicode_char: u16,
        control_key_state: u32,
    },
    WindowBufferSize {
        size: Coord,
    },
}

/// Windows Console Host (`conhost`) Screen Buffer & Input Queue.
pub struct ConsoleHost {
    pub screen: [[CharInfo; CONSOLE_COLS]; CONSOLE_ROWS],
    pub cursor: Coord,
    pub default_attributes: u16,
    pub mode_flags: u32,
    pub dirty: bool,
    input_ring: [Option<ConsoleInputEvent>; MAX_INPUT_EVENTS],
    in_head: usize,
    in_tail: usize,
    in_count: usize,
    pub pending_ctrl_event: Option<u32>,
}

impl ConsoleHost {
    pub const fn new() -> Self {
        let blank = CharInfo {
            unicode_char: b' ' as u16,
            attributes: 0x0007, // Light gray on black
        };
        Self {
            screen: [[blank; CONSOLE_COLS]; CONSOLE_ROWS],
            cursor: Coord { x: 0, y: 0 },
            default_attributes: 0x0007,
            mode_flags: 0x0007, // ENABLE_PROCESSED_INPUT | ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT
            dirty: false,
            input_ring: [None; MAX_INPUT_EVENTS],
            in_head: 0,
            in_tail: 0,
            in_count: 0,
            pending_ctrl_event: None,
        }
    }

    fn scroll_up_one_line(&mut self) {
        for r in 0..CONSOLE_ROWS - 1 {
            self.screen[r] = self.screen[r + 1];
        }
        let blank = CharInfo {
            unicode_char: b' ' as u16,
            attributes: self.default_attributes,
        };
        self.screen[CONSOLE_ROWS - 1] = [blank; CONSOLE_COLS];
    }

    fn advance_newline(&mut self) {
        self.cursor.x = 0;
        self.cursor.y += 1;
        if (self.cursor.y as usize) >= CONSOLE_ROWS {
            self.scroll_up_one_line();
            self.cursor.y = (CONSOLE_ROWS - 1) as i16;
        }
    }

    /// `WriteConsoleW`: writes UTF-16 code units to the screen buffer, advancing the cursor.
    pub fn write_utf16(&mut self, chars: &[u16]) -> usize {
        for &ch in chars {
            match ch {
                0x000D => self.cursor.x = 0, // '\r'
                0x000A => self.advance_newline(), // '\n'
                0x0008 => {
                    // Backspace
                    if self.cursor.x > 0 {
                        self.cursor.x -= 1;
                    }
                }
                _ => {
                    let x = self.cursor.x as usize;
                    let y = self.cursor.y as usize;
                    if y < CONSOLE_ROWS && x < CONSOLE_COLS {
                        self.screen[y][x] = CharInfo {
                            unicode_char: ch,
                            attributes: self.default_attributes,
                        };
                    }
                    self.cursor.x += 1;
                    if (self.cursor.x as usize) >= CONSOLE_COLS {
                        self.advance_newline();
                    }
                }
            }
        }
        self.dirty = true;
        chars.len()
    }

    /// Pushes an input event from the Linux host terminal (`stdin` / PTY) into the console queue.
    pub fn push_input(&mut self, event: ConsoleInputEvent) -> Result<(), NtStatus> {
        if self.in_count >= MAX_INPUT_EVENTS {
            return Err(NtStatus::STATUS_NO_MEMORY);
        }
        self.input_ring[self.in_tail] = Some(event);
        self.in_tail = (self.in_tail + 1) % MAX_INPUT_EVENTS;
        self.in_count += 1;
        Ok(())
    }

    /// `ReadConsoleInputW`: pops the next input record.
    pub fn pop_input(&mut self) -> Option<ConsoleInputEvent> {
        if self.in_count == 0 {
            return None;
        }
        let ev = self.input_ring[self.in_head].take();
        self.in_head = (self.in_head + 1) % MAX_INPUT_EVENTS;
        self.in_count -= 1;
        ev
    }

    /// Signals `CTRL_C_EVENT` or `CTRL_BREAK_EVENT` (e.g. when Linux host receives `SIGINT`).
    pub fn raise_ctrl_event(&mut self, event: u32) {
        self.pending_ctrl_event = Some(event);
    }
}
