use super::{Page, page};

pub(super) const PAGES: &[Page] = &[
    page(
        &["open"],
        "Open a directory in File Explorer",
        "open [--] [DIR]\n\
         Omit DIR to open the current working directory. Relative paths start\n\
         there. The shell stays in the same directory. If WinRust's Explorer\n\
         replacement is enabled, open launches Rust Explorer directly.",
        "open\n    open ..\n    open 'C:\\Program Files'",
    ),
    page(
        &["startup"],
        "Manage opt-in .sh scripts at Windows sign-in",
        "startup [list] | startup add [FILE.sh] | startup disable --all\n\
         startup edit|enable|review|disable|remove|run|log [NAME]\n\
         Omit NAME for %APPDATA%\\winsh\\startup\\startup.sh. Edit uses VISUAL,\n\
         EDITOR or Notepad. Run startup add to name a new script in the startup\n\
         folder and edit it in Vim. Save with :wq to review it for sign-in.\n\
         With a path, add keeps the file in place and uses its name without .sh.\n\
         Add, enable and review ask before enabling automatic execution.\n\
         Changed files are skipped until approved again. Review all dependencies.\n\
         Run tests one script now, even if disabled. Log shows recent output.\n\
         Scripts start independently in USERPROFILE with no terminal or winshrc.\n\
         Disable prevents future launches. Remove forgets the registration and\n\
         preserves the file. Disable --all switches off the sign-in launcher.",
        "startup edit\n    startup run\n    startup enable\n    startup add ~/scripts/backup.sh\n    startup review backup\n    startup log backup\n    startup disable --all",
    ),
    page(
        &["settings.json"],
        "Configure terminal fonts, autosuggestions and the new tab folder",
        "Winsh Terminal creates %APPDATA%\\winsh\\settings.json on first launch.\n\
         Open windows apply saved changes automatically. Invalid edits leave the\n\
         last valid terminal settings in effect.\n\n\
         In the shell section, set autosuggestions to false to hide gray command\n\
         previews at the next prompt. In the terminal section, set font_family\n\
         and font_size_px to change the font. Set search_shortcut to a key\n\
         combination (default \"ctrl+f\") or null to disable the default binding.\n\
         Set new_tab_directory.mode to current, home or custom. For custom,\n\
         include an absolute path in the same object. See man winshrc for\n\
         aliases and the welcome message.\n\n\
         Run winsh --reset-settings to restore settings.json, winsh --reset-keymap\n\
         for keymap.json, or winsh --reset-all for both. Winsh saves each existing\n\
         file to a unique .bak file in the same folder and prints its path.",
        "notepad.exe \"$APPDATA/winsh/settings.json\"\n\n    {\n        \"shell\": { \"autosuggestions\": false },\n        \"terminal\": {\n            \"search_shortcut\": \"ctrl+f\",\n            \"font_size_px\": 16,\n            \"new_tab_directory\": { \"mode\": \"home\" }\n        }\n    }",
    ),
    page(
        &["terminal"],
        "Search scrollback and customize terminal shortcuts and settings",
        "In winsh-terminal, Ctrl+T opens a tab. Ctrl+Left and Ctrl+Right switch tabs.\n\
         Ctrl+Shift+C copies the selection or visible screen. Ctrl+Shift+V pastes.\n\
         Ctrl+F searches this tab's screen and scrollback. Enter finds an older\n\
         match, Shift+Enter a newer one. Esc closes search. Change the shortcut\n\
         with terminal.search_shortcut in settings.json. Explicit bindings in\n\
         keymap.json take priority. Both files live in %APPDATA%\\winsh.\n\
         Run winsh --reset-keymap to restore explicit bindings. Run\n\
         winsh --reset-settings to restore preferences including search and\n\
         zoom shortcuts. Use winsh --reset-all for both files. Winsh prints\n\
         the backup paths so you can undo a reset.\n\
         See man settings.json for appearance and shell autosuggestions.",
        "cat \"$APPDATA/winsh/keymap.json\"",
    ),
    page(
        &["update"],
        "Install the latest stable winsh release",
        "update\n\
         Checks GitHub and installs a newer release without confirmation. The shell\n\
         and terminal installation must be writable. Installed copies silently\n\
         refresh Windows integration when Setup changes. Open tabs stay open. This tab\n\
         switches at a prompt once jobs are cleared. See man version.",
        "version\n    update",
    ),
    page(
        &["pkg"],
        "Install Windows packages with WinGet",
        "pkg install NAME-OR-ID\n\
         Quote names with spaces. For multiple matches use Up/Down and Enter or\n\
         Esc to cancel. python3 installs the Python manager and Python 3.\n\
         An installer may request administrator access.",
        "pkg install python3\n    pkg install Git.Git",
    ),
    page(
        &["ip"],
        "Show local and public IP addresses",
        "ip [--local]\n\
         --local prints active adapter addresses on one line and works offline.\n\
         Without it winsh also contacts api64.ipify.org for your public address.",
        "ip --local",
    ),
    page(
        &["blkid"],
        "Find volume IDs and filesystem labels",
        crate::utilities::BLKID_HELP,
        "blkid -L DATA",
    ),
    page(
        &["df"],
        "Report free space on volumes",
        crate::utilities::DF_HELP,
        "df -h .",
    ),
    page(
        &["du"],
        "Measure disk space used by files and directories",
        crate::utilities::DU_HELP,
        "du -sh .",
    ),
    page(
        &["lsblk"],
        "List disks, partitions and volume mount points",
        crate::utilities::LSBLK_HELP,
        "lsblk -f",
    ),
    page(
        &["diskimage"],
        "Attach a read-only ISO, VHD or VHDX disk image",
        crate::utilities::DISKIMAGE_HELP,
        "diskimage attach setup.iso\n    diskimage detach setup.iso",
    ),
    page(
        &["findmnt"],
        "Find local volume mount paths",
        "findmnt [-n] [-o TARGET,SOURCE,FSTYPE] [-T PATH | -M MOUNTPOINT]\n\
         -T finds the containing mount, -M requires an exact match. -n hides headings.\n\
         -o selects columns in order.",
        "findmnt -T .",
    ),
    page(
        &["mount"],
        "List volumes or assign a local mount path",
        "mount [--] [SOURCE TARGET]\n\
         Omit both arguments to list mounts. Use a volume GUID path from findmnt\n\
         or an existing mount as SOURCE. TARGET must be an unused drive letter or\n\
         an empty NTFS directory. Changing mounts can require elevation.",
        "mount",
    ),
    page(
        &["mountpoint"],
        "Test for an exact volume mount point",
        "mountpoint [-q|--quiet] [--] PATH\n\
         -q suppresses normal output. Status 0 means mounted, 32 an ordinary path\n\
         and 1 a lookup error.",
        "mountpoint C:/",
    ),
    page(
        &["umount"],
        "Remove a volume mount path",
        "umount [--] TARGET\n\
         Remove a drive letter or folder mount. Other paths and the underlying\n\
         folder remain. Check the target with findmnt first.",
        "umount C:/mounts/data",
    ),
];
