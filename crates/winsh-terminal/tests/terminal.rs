use winsh_terminal::{
    input::{self, Key, Modifiers, PasteMode, TextInput},
    terminal::Terminal,
};

#[test]
fn terminal_interprets_cursor_movement_erase_and_attributes() {
    let mut terminal = Terminal::new(5, 20);
    terminal.process(b"first\r\nsecond\x1b[1;1H\x1b[2K\x1b[31;1mred");
    assert_eq!(terminal.screen().contents(), "red\nsecond");
    let cell = terminal.screen().cell(0, 0).unwrap();
    assert_eq!(cell.fgcolor(), vt100::Color::Idx(1));
    assert!(cell.bold());
    terminal.process(b"\x1b[38;2;12;34;56mX");
    assert_eq!(
        terminal.screen().cell(0, 3).unwrap().fgcolor(),
        vt100::Color::Rgb(12, 34, 56)
    );
}

#[test]
fn streamed_reply_and_multiline_prompt_redraw_at_the_previous_tab_stop() {
    // Reduced from Bubble Tea's incremental redraws. The visible cursor
    // starts in the composer at column 32. Both edits start at column 24.
    let mut terminal = Terminal::new(9, 72);
    terminal.process(
        b"\x1b[4;1H  the text of the reply\x1b[6;1H> write a multiline prompt\r\n  with another line here\x1b[7;33H",
    );
    terminal.process(b"\x1b[?25l\x1b[3A\x1b[Zitem\r\n\n\n\n\n\t01\x1b[2A\x1b[22C\x1b[?25h");
    assert_eq!(terminal.screen().cursor_position(), (6, 32));
    terminal.process(b"\x1b[?25l\x1b[Z, ok\r\n\n\t02\x1b[2A\x1b[22C\x1b[?25h");
    let screen = terminal.screen();
    assert_eq!(screen.cursor_position(), (6, 32));
    assert_eq!(
        screen.contents_between(3, 0, 3, 72),
        "  the text of the reply item"
    );
    assert_eq!(
        screen.contents_between(5, 0, 5, 72),
        "> write a multiline prompt"
    );
    assert_eq!(
        screen.contents_between(6, 0, 6, 72),
        "  with another line here, ok"
    );
    // Shortening the line must erase the old suffix at the same location.
    terminal.process(b"\x1b[Z\x1b[K");
    assert_eq!(
        terminal.screen().contents_between(6, 0, 6, 72),
        "  with another line here"
    );
}

#[test]
fn replacing_a_full_width_suffix_does_not_scroll_the_reply() {
    let mut t = Terminal::new(3, 24);
    t.process(b"line one\r\nline two\r\nanswer: previous");
    // Moving from column 16 back to 8 leaves exactly 16 cells on the last line.
    t.process(b"\x1b[Zreplacement text");
    assert_eq!(
        t.screen().contents(),
        "line one\nline two\nanswer: replacement text"
    );
}

#[test]
fn tab_moves_are_streamed_clamped_and_do_not_erase_cells() {
    let mut t = Terminal::new(2, 36);
    for byte in b"abc\x1b[3Ione\x1b[3Ztwo\x1b[0Z" {
        assert!(t.process(&[*byte]).is_empty());
    }
    assert_eq!(t.screen().cursor_position(), (0, 8));
    assert_eq!(t.screen().contents(), "abc     two             one");
    assert_eq!(
        t.process(b"\x1b[65535I\x1b[6n\x1b[65535Z\x1b[6n"),
        b"\x1b[1;36R\x1b[1;1R"
    );
    t.process(b"\x1b[I\x1b[ZI Z\x1b]2;IZ\x07");
    assert_eq!(t.screen().contents(), "I Z     two             one");
    assert_eq!(t.take_title().as_deref(), Some("IZ"));
}

#[test]
fn split_utf8_and_escape_sequences_preserve_unicode_cells() {
    let mut terminal = Terminal::new(5, 20);
    for byte in "\x1b[2;3H日本語 e\u{301} 🦀".as_bytes() {
        terminal.process(&[*byte]);
    }
    assert_eq!(terminal.screen().cell(1, 2).unwrap().contents(), "日");
    assert!(terminal.screen().cell(1, 2).unwrap().is_wide());
    assert!(terminal.screen().cell(1, 3).unwrap().is_wide_continuation());
    assert!(terminal.screen().contents().contains("日本語 e\u{301} 🦀"));
}

#[test]
fn alternate_screen_scrollback_and_resize_keep_screen_state() {
    let mut terminal = Terminal::new(3, 20);
    terminal.process(b"one\r\ntwo\r\nthree\r\nfour");
    terminal.scroll(1);
    assert!(terminal.screen().contents().starts_with("one"));
    terminal.follow_output();
    assert!(terminal.screen().contents().starts_with("two"));
    terminal.process(b"\x1b[?1049happlication");
    assert!(terminal.screen().alternate_screen());
    assert!(!terminal.screen().contents().contains("two"));
    terminal.process(b"\x1b[?1049l");
    assert!(!terminal.screen().alternate_screen());
    assert!(terminal.screen().contents().contains("four"));
    terminal.resize(5, 30);
    assert_eq!(terminal.screen().size(), (5, 30));
    terminal.resize(0, 0);
    assert_eq!(terminal.screen().size(), (1, 1));
}

#[test]
fn selection_copies_visible_unicode_across_soft_wraps_and_hard_breaks() {
    let mut t = Terminal::new(3, 5);
    t.process("a界cde\u{301}f\r\nend".as_bytes());
    t.select((2, 2), (0, 1));
    assert_eq!(t.copy_contents(), "界cde\u{301}f\nen");
    assert_eq!(t.selected_columns(0), Some(1..5));
    assert_eq!(t.selected_columns(1), Some(0..5));
    assert_eq!(t.selected_columns(2), Some(0..2));
    t.process(b"!");
    assert_eq!(t.copy_contents(), "界cde\u{301}f\nen");
    t.process(b"\r\nnext");
    assert_eq!(t.selected_columns(0), None);
    t.scroll(1);
    t.select((0, 1), (0, 3));
    assert_eq!(t.copy_contents(), "界");
    t.follow_output();
    assert_eq!(t.copy_contents(), t.screen().contents());
    t.select((0, 0), (1, 2));
    t.process(b"\x1b[?1049h");
    assert_eq!(t.selected_columns(0), None);
}

#[test]
fn copying_padded_rows_preserves_indentation_and_blank_lines() {
    let mut terminal = Terminal::new(6, 16);
    for line in [
        "## Changes",
        "",
        "  • One — two",
        "    details",
        "  • Three",
    ] {
        terminal.process(format!("{line:16}").as_bytes());
    }
    let expected = "## Changes\n\n  • One — two\n    details\n  • Three";
    assert_eq!(terminal.copy_contents(), expected);
    terminal.select((4, 9), (0, 3));
    assert_eq!(terminal.copy_contents(), &expected[3..]);
    terminal.select((2, 0), (2, 7));
    assert_eq!(terminal.copy_contents(), "  • One");
}

#[test]
fn copying_keeps_real_wraps_and_internal_spaces() {
    let mut terminal = Terminal::new(5, 8);
    terminal.process(b"echo x  y");
    terminal.select((0, 0), (1, 1));
    assert_eq!(terminal.copy_contents(), "echo x  y");
    terminal.process(b"\x1b[?1049hword  a longwordgoes on         end");
    terminal.select((0, 0), (4, 3));
    assert_eq!(terminal.copy_contents(), "word  a longwordgoes on\n\nend");
}

#[test]
fn copying_redrawn_editor_rows_preserves_word_spacing_and_paragraphs() {
    // Vim repaints with absolute cursor moves, leaving no VT soft-wrap flag.
    let mut t = Terminal::new(7, 8);
    t.process(b"\x1b[?1049hone word\x1b[2;1H or two \x1b[3;1Hmore");
    t.process(b"\x1b[4;1H  detail\x1b[6;1Hnew line\x1b[7;1H  indent");
    assert!(!t.screen().row_wrapped(0));
    assert_eq!(
        t.copy_contents(),
        "one word or two more\n  detail\n\nnew line\n  indent"
    );
    t.select((2, 2), (0, 4));
    assert_eq!(t.copy_contents(), "word or two mo");

    // In ordinary shell output, explicit newlines still separate full rows.
    t.process(b"\x1b[?1049lone word\r\n or two \r\nmore");
    assert_eq!(t.copy_contents(), "one word\n or two \nmore");
}

#[test]
fn terminal_answers_queries_and_sanitizes_window_titles() {
    let mut terminal = Terminal::new(24, 80);
    let response = terminal.process(b"\x1b[3;7H\x1b[6n\x1b[5n\x1b[c\x1b[18t");
    assert_eq!(response, b"\x1b[3;7R\x1b[0n\x1b[?1;2c\x1b[8;24;80t");
    terminal.process(b"\x1b]2;project\x07");
    assert_eq!(terminal.take_title().as_deref(), Some("project"));
    assert_eq!(terminal.take_title(), None);
    terminal.process(b"\x1b]0;work;archive\x07");
    assert_eq!(terminal.take_title().as_deref(), Some("work;archive"));
}

#[test]
fn conpty_selects_native_keyboard_input_per_terminal() {
    let mut terminal = Terminal::new(5, 20);
    terminal.process(b"\x1b[?1;90");
    assert!(!terminal.win32_input_mode());
    terminal.process(b"01h");
    assert!(terminal.win32_input_mode());
    assert!(terminal.screen().application_cursor());
    assert!(!Terminal::new(5, 20).win32_input_mode());
    terminal.process(b"\x1b[?1l");
    assert!(terminal.win32_input_mode());
    terminal.process(b"\x1b[?9001l");
    assert!(!terminal.win32_input_mode());
}

#[test]
fn kitty_keyboard_modes_follow_the_screen_and_leave_native_input_intact() {
    let mut t = Terminal::new(5, 20);
    assert_eq!(
        t.process(b"\x1b[?9001h\x1b[?u\x1b[c"),
        b"\x1b[?0u\x1b[?1;2c"
    );
    t.process(b"\x1b[>");
    assert_eq!(t.process(b"5u\x1b[?u"), b"\x1b[?5u");
    assert_eq!(t.process(b"\x1b[?1049h\x1b[?u"), b"\x1b[?0u");
    t.process(b"\x1b[>1u\x1b[=2;2u\x1b[=1;3u");
    assert_eq!(t.kitty_keyboard_flags(), 2);
    assert_eq!(t.process(b"\x1b[?1049l\x1b[?u"), b"\x1b[?5u");
    assert_eq!(t.process(b"\x1b[?1049h\x1b[?u"), b"\x1b[?2u");
    assert_eq!(
        t.process(b"\x1b[<u\x1b[?u\x1b[?1049l\x1b[<u\x1b[?u"),
        b"\x1b[?0u\x1b[?0u"
    );
    assert!(t.win32_input_mode());
    assert_eq!(t.screen().contents(), "");
}

#[test]
fn kitty_keyboard_push_pop_is_bounded_and_ignores_unknown_flags() {
    let mut t = Terminal::new(5, 20);
    t.process(b"\x1b[=63u\x1b[=1;4u\x1b[>9;1u");
    assert_eq!(t.kitty_keyboard_flags(), 31);
    t.process(b"\x1b[>u\x1b[>5u\x1b[<2u");
    assert_eq!(t.kitty_keyboard_flags(), 31);
    for _ in 0..100 {
        t.process(b"\x1b[>1u");
    }
    t.process(b"\x1b[<99u");
    assert_eq!(t.kitty_keyboard_flags(), 0);
}

#[test]
#[cfg(windows)]
fn full_reset_clears_both_keyboard_stacks_across_reads() {
    let mut t = Terminal::new(5, 20);
    t.process(b"\x1b[>1u\x1b[?1049h\x1b[>5u\x1b");
    assert_eq!(
        t.process(b"c\x1b[?u\x1b[?1049h\x1b[?u"),
        b"\x1b[?0u\x1b[?0u"
    );
}

#[test]
fn unicode_paste_tracks_native_and_bracketed_modes() {
    let mut terminal = Terminal::new(5, 20);
    let text = "• item\r\n— 🦀";
    assert_eq!(
        input::paste(text, terminal.paste_mode()),
        "• item\r— 🦀".as_bytes()
    );
    terminal.process(b"\x1b[?9001h");
    assert_eq!(
        input::paste(text, terminal.paste_mode()),
        concat!(
            "\x1b[231;0;8226;1;0;1_\x1b[231;0;8226;0;0;1_ item\r",
            "\x1b[231;0;8212;1;0;1_\x1b[231;0;8212;0;0;1_ ",
            "\x1b[231;0;55358;1;0;1_\x1b[231;0;55358;0;0;1_",
            "\x1b[231;0;56704;1;0;1_\x1b[231;0;56704;0;0;1_",
        )
        .as_bytes()
    );
    terminal.process(b"\x1b[?2004h");
    assert_eq!(
        input::paste(text, terminal.paste_mode()),
        "\x1b[200~• item\r— 🦀\x1b[201~".as_bytes()
    );
}

#[test]
fn keyboard_modes_modifiers_unicode_and_paste_are_encoded_for_the_child() {
    assert_eq!(input::key(Key::Up, Modifiers::default(), false), b"\x1b[A");
    assert_eq!(input::key(Key::Up, Modifiers::default(), true), b"\x1bOA");
    assert_eq!(
        input::key(
            Key::Left,
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
            false
        ),
        b"\x1b[1;5D"
    );
    assert_eq!(
        input::key(Key::Function(12), Modifiers::default(), false),
        b"\x1b[24~"
    );
    assert_eq!(
        input::paste("one\r\ntwo\n", PasteMode::Plain),
        b"one\rtwo\r"
    );
    assert_eq!(
        input::paste("hello", PasteMode::Bracketed),
        b"\x1b[200~hello\x1b[201~"
    );
    let mut text = TextInput::default();
    assert!(text.push(0xd83e).is_empty());
    assert_eq!(text.push(0xdd80), "🦀");
    assert!(text.push(0xd800).is_empty());
    assert_eq!(text.push(b'a' as u16), "\u{fffd}a");
}
