# Windows console host

These are Microsoft's signed ConPTY redistributables, version
`1.23.251008001`, from the `third_party/conpty` distribution in
[node-pty](https://github.com/microsoft/node-pty). The corresponding
[Windows Terminal sources](https://github.com/microsoft/terminal) use the
[MIT license](LICENSE.txt).

Keep each architecture's `conpty.dll` and `OpenConsole.exe` together.
The inbox console host can consume APC messages before Winsh sees them.
The bundled version preserves Kitty graphics commands. The terminal embeds
the pair for its target architecture so portable builds and in-place updates
use the same console host. When upgrading, verify all four Microsoft
Authenticode signatures and run the ConPTY integration tests.
