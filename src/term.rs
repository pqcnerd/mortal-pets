//! Just enough terminal control for `mortal-pet play`: a full-screen view that
//! reads single keypresses.

use std::io::{self, Write};

/// Holds the terminal in single-keypress mode on the alternate screen, and puts
/// everything back when dropped.
pub struct Screen {
    #[cfg(unix)]
    original: libc::termios,
}

impl Screen {
    #[cfg(unix)]
    pub fn enter() -> io::Result<Screen> {
        use std::io::IsTerminal;
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(io::Error::other("play needs a terminal"));
        }
        // SAFETY: termios is plain data, and tcgetattr fills it in for a descriptor
        // that was just checked to be a terminal.
        let original = unsafe {
            let mut termios: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut termios) != 0 {
                return Err(io::Error::last_os_error());
            }
            termios
        };
        let mut raw = original;
        // No line buffering, no echo, and Ctrl-C arrives as a key so that leaving
        // always goes through Drop.
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG);
        raw.c_cc[libc::VMIN] = 0;
        raw.c_cc[libc::VTIME] = 0;
        // SAFETY: `raw` is a valid termios derived from the one just read.
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) } != 0 {
            return Err(io::Error::last_os_error());
        }
        print!("\x1b[?1049h\x1b[?25l");
        io::stdout().flush()?;
        Ok(Screen { original })
    }

    #[cfg(not(unix))]
    pub fn enter() -> io::Result<Screen> {
        Err(io::Error::other("play is only available on Unix terminals"))
    }

    /// How many lines fit.
    #[cfg(unix)]
    pub fn rows(&self) -> usize {
        // SAFETY: winsize is plain data, filled in by the ioctl if it succeeds.
        unsafe {
            let mut size: libc::winsize = std::mem::zeroed();
            match libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) {
                0 if size.ws_row > 0 => size.ws_row as usize,
                _ => 24,
            }
        }
    }

    #[cfg(not(unix))]
    pub fn rows(&self) -> usize {
        24
    }

    /// Replace what is on screen. Lines that do not fit are left off the bottom.
    pub fn draw(&self, frame: &str) -> io::Result<()> {
        let mut out = io::stdout().lock();
        write!(out, "\x1b[H")?;
        let fits = self.rows().saturating_sub(1);
        for line in frame.lines().take(fits) {
            writeln!(out, "{line}\x1b[K")?;
        }
        write!(out, "\x1b[J")?;
        out.flush()
    }

    /// Wait up to `millis` for a keypress.
    #[cfg(unix)]
    pub fn key(&self, millis: i32) -> Option<u8> {
        let mut fd = libc::pollfd { fd: libc::STDIN_FILENO, events: libc::POLLIN, revents: 0 };
        let mut byte = 0u8;
        // SAFETY: poll is given one valid pollfd; read is given one byte of buffer.
        unsafe {
            if libc::poll(&mut fd, 1, millis) <= 0 {
                return None;
            }
            match libc::read(libc::STDIN_FILENO, (&raw mut byte).cast(), 1) {
                1 => Some(byte),
                _ => None,
            }
        }
    }

    #[cfg(not(unix))]
    pub fn key(&self, _millis: i32) -> Option<u8> {
        None
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // SAFETY: restores the settings read in `enter`.
        #[cfg(unix)]
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.original);
        }
        print!("\x1b[?25h\x1b[?1049l");
        let _ = io::stdout().flush();
    }
}
