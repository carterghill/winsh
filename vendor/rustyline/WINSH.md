This is the MIT-licensed source of rustyline 17.0.2 from crates.io, with
the examples omitted. The upstream editor measures its prompt once and
does not expose a way to replace it during a read.

Winsh adds Helper::poll_prompt in lib.rs. The main input loop in keymap.rs
checks this hook between commands. While an update is pending, the Windows
and Unix readers wait for input for up to 40 ms at a time. Input wakes the
reader immediately. The normal blocking read resumes after the update.

In edit.rs the editor borrows the new prompt from its helper, measures it
and refreshes from the previous layout. The layout calculation in tty/mod.rs
also handles a newline at an exact wrap boundary. The live regression test
is in crates/winsh-terminal/tests/conpty.rs.
