use super::{Page, page};

pub(super) const PAGES: &[Page] = &[
    page(
        &["winsh"],
        "Start the shell, run scripts or invoke a bundled utility",
        "winsh [-c COMMAND [NAME [ARG ...]] | [--] SCRIPT [ARG ...]]\n\
         winsh --no-rc    Start without reading or creating winshrc\n\
         winsh --utility NAME [ARG ...]\n\
         winsh --edit-winshrc | --edit-settings | --edit-keymap\n\
         winsh --reset-settings | --reset-keymap | --reset-all\n\n\
         Edits use EDITOR. If unavailable, choose Vim or Nano to save in\n\
         winshrc and reload it, or use VISUAL once if available. Windows can\n\
         install the chosen editor with pkg. Missing files use bundled defaults.\n\n\
         Restore settings.json with --reset-settings, keymap.json with\n\
         --reset-keymap, or both with --reset-all. Winsh prints the path of\n\
         each .bak backup. Your winshrc and command history stay intact.\n\n\
         With no arguments, read the terminal or standard input. With -c, NAME\n\
         sets $0 and the remaining arguments start at $1. See man winshrc.",
        "winsh -c 'help'\n    winsh ./build.sh debug\n    winsh --utility ls -A",
    ),
    page(
        &["help", "man"],
        "Browse the offline winsh manual",
        "help | man [COMMAND] | man -k [KEYWORD] | help --all\n\
         Both commands accept the same arguments. Search matches names and summaries.\n\
         Pages describe winsh commands even when an alias or function shadows them.\n\
         Use type NAME to check what runs or alias NAME to see a shortcut.",
        "help prompt\n    man -k directory",
    ),
    page(
        &["paths"],
        "Quote Windows paths and run native programs",
        "Use forward slashes or single-quote literal backslashes. Double quotes\n\
         allow variable expansion. Use ./ for programs in the current directory.\n\
         A leading & invokes a command. A trailing & starts a background job.\n\
         Assign scalars with name=value or $name = value; quote spaces in values.",
        "cd 'C:\\Program Files'\n    & './my program.exe'",
    ),
    page(
        &["winshrc"],
        "Customize the welcome message, prompt and aliases at startup",
        "Winsh runs this script when you open an interactive shell. Scripts and\n\
         winsh -c skip it. On Windows, edit %APPDATA%\\winsh\\winshrc. On Unix, use\n\
         $XDG_CONFIG_HOME/winsh/winshrc or ~/.config/winsh/winshrc.\n\n\
         If startup fails, run winsh --no-rc to skip winshrc for one session.\n\
         Edit or remove the welcome block to change or hide the startup message.\n\
         Add aliases on their own lines. See man prompt for prompt formatting.\n\
         Open a new tab to apply changes or source the file to run it again.",
        "winsh --edit-winshrc\n    # Add this line to winshrc\n    alias ll='ls -A'\n    # Reload on Windows\n    source \"$APPDATA/winsh/winshrc\"",
    ),
    page(
        &["prompt"],
        "Customize the prompt and read Git status",
        "Set PROMPT or PS1 for the next command and PS2 for continued input.\n\
         %~ shows the path, %1~ the folder, %? the last status, %T the time.\n\
         The starter Git segment counts staged (+), unstaged (!), untracked (?)\n\
         and conflicted (~) entries. Green means clean, amber means changes.\n\
         Save your theme in winshrc. See man winsh_prompt_info.",
        "PROMPT='%F{cyan}%~%f $ '",
    ),
    page(
        &["clear", "cls"],
        "Clear the visible terminal screen",
        "clear | cls\n\
         Erase the screen and move the cursor to the top left. This keeps\n\
         command history and terminal scrollback.",
        "clear",
    ),
    page(
        &["history"],
        "List, recall or clear interactive commands",
        "history [COUNT] | history -c\n\
         List numbered entries or just the most recent COUNT. Use -c to clear\n\
         this session and the saved file. Other open tabs keep their own lists.\n\
         By default, prefix a command with a space to skip its entire entry.\n\
         HISTCONTROL=ignoreboth combines ignorespace and ignoredups.\n\
         Press Up to recall a command, edit it and press Enter to run it again.\n\
         Or type the first few letters of a previous command. At the end of the\n\
         line, press Right to accept the gray suggestion, then Enter to run it.\n\
         New sessions load up to 1,000 commands from your history file.\n\
         On Windows the default file is %LOCALAPPDATA%\\winsh\\history.\n\
         Set WINSH_HISTORY_FILE before starting winsh to choose a history file.\n\
         An empty value keeps history in memory.",
        "history 10\n    history | grep git\n    history -c\n    WINSH_HISTORY_FILE='' winsh",
    ),
    page(
        &["pipelines"],
        "Pipe output to commands and redirect files",
        "A | B sends stdout from A into B. Use |& to include stderr.\n\
         < reads a file, > replaces it, >> appends. Redirections apply left to right.\n\
         Use >log 2>&1 for both streams. See man set for pipefail.",
        "help --all | grep file\n    ls -1 >names.txt",
    ),
    page(
        &["ls"],
        "List files and directories",
        "ls [-1aAd] [OPTIONS] [--] [PATH ...]\n\
         List the current directory by default. -1 prints one name per line.\n\
         -A includes dotfiles, -a also lists . and .., -d lists directories themselves.\n\
         Run alias ls to inspect the interactive shortcut or \\ls to bypass it.\n\
         The default alias adds --color --icons --directories-first. Both styling\n\
         flags take =auto, =always or =never. Redirected output defaults to plain names.\n\
         Status 1 means an entry failed, 2 means an option, operand or output error.",
        "ls -A --icons=never\n    \\ls -1",
    ),
    page(
        &["head"],
        "Print the first lines or bytes of files or standard input",
        "head [-qv] [-n COUNT | -c COUNT] [--] [FILE ...]\n\
         Print 10 lines by default. Use -n (--lines) or -c (--bytes). A negative\n\
         count omits the last COUNT lines or bytes. -5 is short for -n 5.\n\
         Read stdin with no files or for each -. Multiple files get headers.\n\
         Use -q (--quiet) to hide headers or -v (--verbose) to force them.\n\
         Line mode preserves CRLF and a partial final line. See man tail.\n\
         Returns 1 on invalid options or I/O errors.",
        "head -n 5 notes.txt\n    ls -1 | head -20\n    head -c 64 data.bin >prefix.bin",
    ),
    page(
        &["tail"],
        "Print the last lines or bytes or follow a growing log file",
        "tail [-fqv] [-n COUNT | -c COUNT] [--] [FILE ...]\n\
         Print 10 lines by default. Use -n (--lines) or -c (--bytes). Use +N to\n\
         start at line or byte N, counting from 1. -5 is short for -n 5.\n\
         Read stdin with no files or for each -. Multiple files get headers.\n\
         -q (--quiet) hides headers and -v (--verbose) forces them.\n\
         -f (--follow) watches open regular files for appended data until Ctrl+C.\n\
         It restarts on truncation and keeps the original file on rename.\n\
         Returns 1 on invalid options or I/O errors. See man head.",
        "tail -n 20 build.log\n    tail -n +2 data.csv\n    tail -n 0 -f build.log",
    ),
    page(
        &["wc"],
        "Count lines, words, characters and bytes",
        "wc [-lwcmL] [--] [FILE ...]\n\
         Default columns are lines, words and bytes. -l (--lines) counts LF\n\
         bytes, -w (--words) counts whitespace-separated words, -m (--chars)\n\
         counts UTF-8 characters and -c (--bytes) counts all bytes.\n\
         -L (--max-line-length) shows maximum display width with 8-column tab stops.\n\
         CRLF counts as one newline. A partial final line adds no LF.\n\
         Read stdin with no files or for each -. Multiple files get a total.\n\
         Returns 1 on invalid options or I/O errors.",
        "wc notes.txt\n    grep -i error build.log | wc -l\n    wc -mc a.txt b.txt",
    ),
    page(
        &["sleep"],
        "Pause for a duration in seconds, minutes, hours or days",
        "sleep [--] NUMBER[UNIT] ...\n\
         Use s for seconds (the default), m for minutes, h for hours or d for\n\
         days. Fractional values are allowed. Multiple durations are added.\n\
         Missing, negative or invalid durations return 1.",
        "sleep 0.25\n    sleep 1m 30s && echo ready",
    ),
    page(
        &["env"],
        "Show exported environment variables or run a command with temporary values",
        "env [-i] [-u NAME]... [-0] [--] [NAME=VALUE ...] [COMMAND [ARG ...]]\n\
         Print exported values as NAME=VALUE. -0 (--null) uses NUL separators.\n\
         -i (--ignore-environment) or - starts empty. -u NAME (--unset=NAME) removes\n\
         a variable before assignments take effect. Repeat -u for more names.\n\
         With COMMAND, run a bundled utility or external program in the modified\n\
         environment. The current session stays unchanged. Use export to persist\n\
         changes. -0 is only for listing. Returns the command's status, 125 on\n\
         env errors, 126 on launch failure or 127 for a missing program.",
        "env | grep '^PATH='\n    env -i MODE=test\n    env MODE=test winsh -c 'echo \"$MODE\"'",
    ),
    page(
        &["tee"],
        "Copy standard input to standard output and files",
        "tee [-a | --append] [--] [FILE ...]\n\
         Create or overwrite each file. Use -a to append. With no files, copy\n\
         stdin to stdout. Preserve all bytes, including NUL and CRLF.\n\
         Returns 1 on invalid options or I/O errors. A failed file does not\n\
         prevent writes to the other files.",
        "ls -1 | tee names.txt | wc -l\n    echo done | tee -a build.log",
    ),
    page(
        &["cat"],
        "Concatenate files or standard input",
        "cat [-bnu] [--] [FILE ...]\n\
         Read stdin with no files or for each -. Number lines across files with -n.\n\
         -b numbers only nonempty lines and overrides -n. -u is already the default.\n\
         Returns 0 on success or 1 on error.",
        "cat -n 'notes today.txt'\n    cat a.txt b.txt >combined.txt",
    ),
    page(
        &["grep"],
        "Search files or standard input for matching lines",
        "grep [-EFivncqHhr] [-e PATTERN ...] [--] [PATTERN] [FILE ...]\n\
         Use basic regex by default, -E for extended regex or -F for literal text.\n\
         Repeat -e for alternatives. -i ignores case, -v selects nonmatches.\n\
         -n shows line numbers, -H adds filenames, -h hides them, -c counts matches\n\
         by line and -q stops silently on a match. -r searches directories recursively.\n\
         With no files, search stdin or the current directory with -r.\n\
         Returns 0 for a match, 1 for none, 2 for errors.",
        "grep -inE 'warn|error' app.log\n    help --all | grep -i file",
    ),
    page(
        &["mkdir"],
        "Create directories",
        "mkdir [-p] [--] DIR ...\n\
         -p creates missing parents and accepts existing directories.",
        "mkdir -p project/src",
    ),
    page(
        &["touch"],
        "Create files or update timestamps",
        "touch [-acm] [--] PATH ...\n\
         -a updates access time, -m modification time. Default updates both.\n\
         -c skips missing files. Existing contents are preserved.",
        "touch notes.txt",
    ),
    page(
        &["cp"],
        "Copy files or directory trees",
        "cp [-rR] [--] SOURCE ... DEST\n\
         -r or -R copies trees. Existing files can be overwritten. Multiple sources\n\
         require a destination directory. Use source/. to merge contents.",
        "cp notes.txt backup.txt\n    cp -r src/. backup",
    ),
    page(
        &["mv"],
        "Rename or move files and directories",
        "mv [--] SOURCE ... DEST\n\
         Existing files can be replaced. Multiple sources require a directory.\n\
         Across drives, winsh copies before removing originals.",
        "mv draft.txt final.txt",
    ),
    page(
        &["rm"],
        "Remove files or directory trees",
        "rm [-frR] [--] PATH ...\n\
         -r or -R recursively deletes directory trees. -f ignores missing files.\n\
         Removing a junction removes the link. Check paths before deleting.",
        "rm -- old-draft.txt",
    ),
    page(
        &["cd"],
        "Change the working directory",
        "cd [-LP] [--] [DIR]\n\
         Omit DIR for home, use - for the previous directory. -L uses logical paths,\n\
         -P resolves links. See man paths.",
        "cd 'my folder'\n    cd -",
    ),
    page(
        &["pwd"],
        "Print the working directory",
        "pwd [-LP]\n\
         -L uses the logical path. -P resolves links.",
        "pwd -P",
    ),
    page(
        &["alias"],
        "Look up, list or define command shortcuts",
        "alias [--] [NAME[=VALUE] ...]\n\
         alias NAME prints the definition in reusable shell syntax. Use alias\n\
         alone to list all definitions. A missing name returns status 1.\n\
         alias NAME='command args' creates or replaces a shortcut. Put it in\n\
         winshrc to keep it across sessions. See man unalias to remove it.\n\
         Use type -a NAME to see what the alias hides or which NAME to find\n\
         an external file. A leading backslash bypasses an alias for one call.",
        "alias ll='ls -A'\n    alias ll\n    type -a ll\n    \\ls -1",
    ),
    page(
        &["unalias"],
        "Remove aliases from this session",
        "unalias [--] NAME ... | unalias -a\n\
         Inspect a shortcut with alias NAME before removing it. Use -a to clear\n\
         all aliases. A missing name returns 1. Use type NAME to check what\n\
         runs afterward. See man winshrc to change future sessions.",
        "alias ls\n    unalias ls\n    type ls",
    ),
    page(
        &["version"],
        "Print the running winsh version",
        "version\n\
         Shows the same version as winsh --version.",
        "version",
    ),
    page(
        &["winsh_prompt_info"],
        "Fill prompt variables for a custom Git theme",
        "winsh_prompt_info\n\
         Sets prompt_os, prompt_parent, prompt_folder, prompt_branch,\n\
         prompt_git_changes and prompt_git_tracking for use in a prompt function.\n\
         See the starter winshrc for a complete theme.",
        "winsh_prompt_info\n    echo \"$prompt_branch\"",
    ),
    page(
        &["jobs"],
        "List background jobs and their status",
        "jobs\n\
         Append & to launch in the background. Use the job number with fg, bg,\n\
         stop, wait or kill. In winsh-terminal Ctrl+Z stops a foreground job.",
        "ls -1 >names.txt &\n    jobs",
    ),
    page(
        &["fg"],
        "Resume a job in the foreground",
        "fg [JOB]\n\
         Wait for the job. Ctrl+C interrupts it. See man jobs.",
        "fg %1",
    ),
    page(
        &["bg"],
        "Resume a stopped job in the background",
        "bg [JOB]\n\
         Find job numbers with jobs.",
        "bg %1",
    ),
    page(
        &["wait"],
        "Collect background job exit status",
        "wait [JOB ...]\n\
         With no arguments wait for running jobs. $! identifies the latest worker.",
        "wait \"$!\"",
    ),
    page(
        &["stop"],
        "Pause a background job",
        "stop JOB\n\
         Resume with bg or fg.",
        "stop %1",
    ),
    page(
        &["kill"],
        "Terminate a job or signal the shell",
        "kill JOB\n\
         On Windows terminating a job ends its process tree. Check jobs first.",
        "kill %1",
    ),
    page(
        &["exit"],
        "End the shell with a status",
        "exit [STATUS]\n\
         Defaults to the last command status.",
        "exit 0",
    ),
    page(
        &[":", "true"],
        "Return success",
        ": [ARG ...] | true\n\
         Return status 0.",
        "true && echo yes",
    ),
    page(
        &["false"],
        "Return failure",
        "false\n\
         Return status 1.",
        "false || echo no",
    ),
    page(
        &["echo"],
        "Print words separated by spaces",
        "echo [-n] [WORD ...]\n\
         -n omits the newline. Use printf for escapes.",
        "echo \"$HOME\"",
    ),
    page(
        &["printf"],
        "Print formatted values",
        "printf FORMAT [VALUE ...]\n\
         The format repeats. Use %s for text, %b for escapes, %d or %i for integers,\n\
         %u, %x, %X or %o for unsigned values and %% for a percent sign.",
        "printf '%s\\n' one two",
    ),
    page(
        &["test", "["],
        "Check files, strings or numbers",
        "test EXPR | [ EXPR ]\n\
         Use -e for existence, -f for files, -d for directories, -z for empty text,\n\
         = for string equality or -eq for integers. True returns 0. Keep ] separate.",
        "[ -d src ] && echo found",
    ),
    page(
        &["export"],
        "Pass variables to child processes",
        "export NAME[=VALUE] ...\n\
         Export scalar values to the environment.",
        "export EDITOR=code",
    ),
    page(
        &["unset"],
        "Remove variables or functions",
        "unset [-v|-f] NAME ...\n\
         -f removes functions, -v variables.",
        "unset temp",
    ),
    page(
        &["local"],
        "Declare a function-local variable",
        "local NAME[=VALUE] ...\n\
         Use inside functions. See man declare for attributes.",
        "greet() { local who=world; echo \"$who\"; }",
    ),
    page(
        &["set"],
        "Set shell options or positional arguments",
        "set [-eu] [-o pipefail] | set -- [ARG ...]\n\
         -e exits on untested failures, -u flags unbound variables. pipefail returns\n\
         the rightmost failing pipeline status. Use + to disable options.\n\
         On Windows, set +o powershell disables interactive PowerShell fallback.\n\
         Use set -o powershell to enable it again.",
        "set -euo pipefail",
    ),
    page(
        &["shift"],
        "Drop positional arguments",
        "shift [COUNT]\n\
         Drop one by default. Remaining arguments are renumbered from $1.",
        "set -- one two; shift; echo \"$1\"",
    ),
    page(
        &["return"],
        "Leave a function or sourced file",
        "return [STATUS]\n\
         Pass an exit status to the caller.",
        "ok() { return 0; }",
    ),
    page(
        &["break"],
        "Leave a loop",
        "break [COUNT]\n\
         Exit the innermost loop or COUNT nested loops.",
        "while true; do break; done",
    ),
    page(
        &["continue"],
        "Skip to the next loop iteration",
        "continue [COUNT]\n\
         Resume the innermost loop or the loop COUNT levels out.",
        "for n in a b; do [ \"$n\" = a ] && continue; echo \"$n\"; done",
    ),
    page(
        &["source", "."],
        "Run a script in the current shell",
        "source FILE [ARG ...] | . FILE [ARG ...]\n\
         Changes to variables and functions persist. Only load trusted files.",
        "source ./settings.sh",
    ),
    page(
        &["read"],
        "Read one line from standard input",
        "read [-r] [NAME ...] | read [-r] -a ARRAY\n\
         Removes the terminating LF or CRLF. -r preserves backslashes.\n\
         Set REPLY by default or split into fields using IFS.",
        "read -r line <notes.txt",
    ),
    page(
        &["type"],
        "Explain command lookup for aliases, functions, builtins and files",
        "type [-afptP] [--] NAME ...\n\
         Show what runs for each name. Use alias NAME for a reusable definition.\n\
         -a lists all matches in lookup order. -f skips functions.\n\
         -t prints alias, keyword, function, builtin or file. Bundled utilities\n\
         count as builtin.\n\
         -p prints a path only if the selected command is a file. -P searches\n\
         for external files like which, even when a shortcut takes precedence.\n\
         Returns 1 if any name is missing. Invalid options return 2.",
        "type ls\n    type -a ls\n    type -t cd\n    type -P git",
    ),
    page(
        &["which"],
        "Find external commands on PATH even when aliases hide them",
        "which [-a] [--] NAME ...\n\
         Print the first external file for each name, or all matches with -a.\n\
         Explicit paths bypass PATH. On Windows, a bare name tries .exe, .cmd,\n\
         .bat and then the exact name in each directory.\n\
         which skips aliases, functions, builtins and bundled utilities.\n\
         Use alias NAME to print a shortcut or type -a NAME to see all matches.\n\
         Missing names produce no output and return 1. Invalid usage returns 2.",
        "which git\n    which -a python\n    alias ls\n    type -a ls",
    ),
    page(
        &["command"],
        "Look up names or bypass aliases and shell functions",
        "command -v [--] NAME ... | command [--] NAME [ARG ...]\n\
         -v prints an alias definition, shell name or file path. It succeeds\n\
         if any requested name resolves. Use type NAME for an explanation or\n\
         which NAME for the external file. Without -v, run the builtin, bundled\n\
         utility or program directly, bypassing aliases and functions.",
        "command -v ls\n    command ls -1\n    command -v git >/dev/null && echo found",
    ),
    page(
        &["getopts"],
        "Parse short options in scripts",
        "getopts OPTSTRING NAME [ARG ...]\n\
         Follow a letter with a colon to require a value in OPTARG.\n\
         OPTIND tracks the next argument. Returns 1 at the end.",
        "while getopts ab: opt; do echo \"$opt\"; done",
    ),
    page(
        &["trap"],
        "Handle signals or script exit",
        "trap ACTION EVENT ... | trap -p\n\
         Events include EXIT, ERR, HUP, INT and TERM. Use - to restore defaults.",
        "trap 'echo done' EXIT",
    ),
    page(
        &["exec"],
        "Launch a final program or keep redirections",
        "exec [--] [PROGRAM ARG ...]\n\
         A successful launch ends this session with the program status.\n\
         Without a program, redirections persist.",
        "exec >log.txt 2>&1",
    ),
    page(
        &["setopt", "unsetopt"],
        "Enable or disable prompt substitution",
        "setopt PROMPT_SUBST | unsetopt PROMPT_SUBST\n\
         Enable or disable expansion of variables and commands in prompt strings.",
        "setopt PROMPT_SUBST",
    ),
    page(
        &["declare", "typeset"],
        "Set variable attributes or inspect bindings",
        "declare [OPTIONS] NAME[=VALUE] ... | typeset [OPTIONS] NAME ...\n\
         -a indexed array, -A associative array, -i integer, -r read-only, -x export.\n\
         -p prints the binding. Use -g for global scope.",
        "declare -i count=2",
    ),
    page(
        &["readonly"],
        "Protect variables from reassignment",
        "readonly NAME[=VALUE] ...\n\
         Use -p to inspect bindings.",
        "readonly limit=10",
    ),
    page(
        &["mapfile", "readarray"],
        "Read records into an array",
        "mapfile [-t] [-d DELIM] [ARRAY] | readarray [-t] [ARRAY]\n\
         -t strips delimiters, including LF or CRLF in newline mode.\n\
         Defaults to newline-delimited records in MAPFILE.",
        "mapfile -t lines <notes.txt",
    ),
];
