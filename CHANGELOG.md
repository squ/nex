# Changelog

## Unreleased

- Selected rows in popovers and menus use white text on saturated accents (and Switch/Slider knobs stay white), and the terminal scrollbar can now be hovered, clicked, and dragged to scrub scrollback history.
- Scrolling a terminal, dragging the edge between panes and moving through the Command Palette are smoother. A scrolled terminal moves the rows it has already drawn and draws only the new ones; panes tell their programs a new size once the drag rests; and an update from the server touches only the views of what changed.
- Connect to a Rex server over HTTP or HTTPS from Settings ▸ Remote Hosts or the session switcher. Nex opens the server’s sessions and streams its terminals. Use Local Nex in the switcher to return to your local sessions.
- Opening Settings (⌘, / Ctrl+, menu item, or sidebar button) or Diagnostics while already open brings the existing window to the front and focuses it, keeping the current Settings page.
- Settings ▸ Developer and copied version info now show the packaged app's version (`shellInfo().version`) rather than the crate's `Cargo.toml` version; release builds pass `NEX_VERSION` to Rust crates as well.
- Settings ▸ Terminal's font picker now enumerates all system-installed monospaced fonts (CoreText on macOS, GDI on Windows, `fc-list` on Linux) with a Monospaced / All Fonts filter.
- Settings ▸ Terminal adds live support for Force theme palette for text, Bold text uses bright colors (Off / Standard ANSI / Always), segmented Cursor style (Block / Bar / Underline), Blink speed (Off / Slow / Normal / Fast), Adjust thickness, Rounded corners, Smooth movement, Force style, macOS Option key (Automatic / Alt / Special characters), and Smooth scrolling.
- Settings ▸ Developer adds a Show FPS monitor switch (and Toggle FPS Monitor in the Command Palette), and macOS Liquid Glass background translucency is tightened to match Rex's denser frosted chrome.
- The terminal's cursor glides to its next cell instead of jumping. Settings ▸ Interface ▸ Animation sets how fast, and Off turns it off, as does the system's reduced motion.
- Settings ▸ Plugins installs plugins with one press (DiffDeck, Linear, Jira, Homemade), with a page for each plugin's options, API key (kept in the macOS Keychain) and shortcuts. It also updates, turns off and uninstalls them. No terminal or `init.lua` needed.
- Plugins and Developer have their own icon colors in Settings, and the pane header's buttons match Rex's size and spacing.
- Files dropped on a terminal, or copied in Finder or Explorer and pasted, go in as their paths, so Claude Code and other agents can read them. An image dragged out of a web page is saved to a temporary file first.
- A click opens a link in the terminal, whole where it wraps over several lines. Where the program takes the mouse, hold Cmd (Ctrl).
- The update notice is a capsule, as Rex's: it says what the update is doing, stays until you close it, and offers Relaunch Now.
- A selection takes in the last letter the pointer passed, however far along the row, and programs that take the mouse (Claude Code) get the cell under the pointer.
- A window in the background is opaque under Glass.
- A press on the Dock icon brings the main window back, minimized or closed.
- Tab icons have no shadow, and one alone is landscape, as in Rex. A sidebar tab's close button is round when hovered.
- Stacked tab icons (Rex's icon stack): split-pane tabs show up to 3 layered program/agent icons (Antigravity, Claude, Codex, Gemini, Cursor, Neovim/Vim, Git, Docker, SSH, Cargo/NSH, Node/Python, and shells) inside a 22 × 22 pt square frame with live foreground process detection in `nex-core`, matching monochrome pane header glyphs, pathless OSC title + `cwd` pairing, and live controls in Settings ▸ Interface ▸ Tabs (`tabIconCount`, `tabIconColor`, `shellIconTheme`).
- Native support for Rex's `SuperDesignTokens` theme format (`--super-*` semantic tokens) across all 41 built-in Rex themes and Rex `themes.json` import, with third-party copyright notices in `THIRD_PARTY_NOTICES.md`.
- Terminal panes stay opaque in their theme's exact `--super-term-bg` color under macOS Glass without muddying inactive light panes.
- Settings cards, sidebar, search field, and selection row follow Rex's grouped elevation hierarchy when "Tint with theme" is enabled, with a single-layer glass surface and two-line bevel divider.
- Sidebar tabs match Rex's 30 pt height with native macOS 27 interactive Liquid Glass (`regular interactive`), and narrowing the sidebar hides secondary title-bar buttons instead of clipping `+`.
- On Omarchy, Settings ▸ Themes has a System theme: Omarchy's current one. Chosen for Light or Dark Mode, the terminal follows `omarchy theme set` as the desktop changes theme.
- On Omarchy (and other Wayland desktops), Omarchy's keymap with Super itself takes the Super keys from the system while a Nex window is focused: Super+W, Super+arrows, Super+1–9 and the rest reach Nex instead of moving Hyprland's windows and workspaces. Other windows keep Omarchy's keys.
- Super can also stand for Ctrl, Shift or Ctrl+Shift, besides Alt. The Fn key is not offered: keyboards handle it themselves and never send it to an app.

## 0.1.2

- Nex counts anonymous usage: the screens opened and a few actions, never what is in a terminal. Settings ▸ General ▸ Share anonymous usage turns it off.
- On macOS, more than about eighty panes can be open at once; new ones failed with "dup of fd 253 failed".
- Focus Pane Left, Right, Up and Down go around: past the tab's edge comes the pane at the opposite one.
- Activity no longer shows in pane headers or on the tabs' icons. The sidebar still shows it, and "Show activity in the sidebar" turns it off.
- `nexd --rex-listen` accepts Rex clients (`unix://PATH` or loopback `HOST:PORT`), sharing Nex sessions, tabs, panes and terminal streams with the `rex` CLI and Rex app. Non-loopback TCP requires `--rex-allow-anonymous`.

## 0.1.1

- In-app notices are glass, as the panes are: what is behind shows through, and their edge catches the light.
- Green Black is the app's icon unless you chose another: the green screen in a dark case.
- The app's icon is as large as the others in the macOS Dock, in every colorway: its margin was applied twice.

## 0.1.0

The first release of Nex, an open-source clone of Rex, the terminal.

- Sessions, tabs and splits that keep running when the window closes.
- Ghostty's terminal engine (libghostty-vt): true color, the Kitty keyboard protocol, mouse reporting, hyperlinks,
  prompt marks and the working directory.
- Command Palette, Session Switcher, Find, and the Activity popover for programs and coding agents (OSC 7501).
- Themes: Rex's Merino Light and Dark, built-in themes, a theme editor, Ghostty and iTerm2 theme import, and the
  window tinted with the theme.
- Settings for the interface, tabs, panes, terminal (shell, font, cursor, selection), shortcuts and notifications.
- Two keymaps: Default (Rex's keys) and Omarchy (Super keys for panes and tabs).
- The shell of your choice for new panes on Windows: PowerShell, Nushell, Command Prompt.
- Windows (x86_64), macOS (Apple silicon) and Linux (x86_64).

In detail:

- Ctrl+Alt+I and Ctrl+Alt+M reach the program on macOS; before they sent nothing.
- Nex has its own icon: a green pixel prompt and cursor on a dark screen in a gray case, in the taskbar, the Dock, Settings ▸
  General and the first launch. Settings ▸ General ▸ App Icon picks one of ten colorways.
- A light theme tints the window in its own hue, a step darker than the panes, instead of a grey: an inactive
  window's title bar no longer clashes with the panes under it.
- Compact panes: hiding the sidebar gives the panes the whole window instead of bringing a tab bar in at the top;
  the keys switch tabs.
- Install Nex with one command on macOS and Linux (`install.sh`) and Windows (`install.ps1`), from https://huacnlee.github.io/nex/.
- Split Best Fit (Omarchy's Super+Enter) splits the pane under the pointer, and the focused one when there is none.
- An inactive pane's buttons show when the pointer is over its terminal, not only over its header.
- Toolbar layout (Settings ▸ Interface ▸ Toolbar), as Rex's: the tabs in a bar above or below the panes, or in the
  sidebar on the left or the right. Toggle Toolbar Layout switches between the bar above and the sidebar.
- Pasting an image works in programs that paste images themselves (Claude Code): with no text on the clipboard,
  Paste sends them Ctrl+V to read it, as Windows Terminal does.
- The first launch shows Nex's mark breathing over "Starting a shell…", with dots stepping in turn.
- Pop-up menus in Settings are as wide as their longest item: "Automatic (Windows PowerShell)" no longer wraps
  over the next one.
- Onboarding: choose the keymap (Default or Omarchy) and Omarchy's Super key, with the shortcuts shown following the
  choice; the page takes the pane style as it is picked, and its buttons are neutral instead of blue.
- Glass on macOS: the panes let the window's material through, in light and dark, as they do on Windows; before they
  were all but opaque. The toolbar's selected tab is one pill of glass, as in the sidebar, not a pill in a capsule.
- The selected tab's and the panes' edges are light along the top and bottom that fades at the sides, as Rex's, in
  place of borders; light panes are less white. A window that is not the active one turns opaque.
- Glass on macOS: the Command Palette, popovers, dialogs and the find bar show what is behind them, with one hairline
  edge and a lighter shadow.
- Closing a pane, tab or session no longer asks, unless a program is running in it, in front or in the background
  (Settings ▸ Interface ▸ Closing can still ask always, or never).
- Shortcuts work on Windows: it starts on the Default keymap (Ctrl+Shift+…), as Windows keeps most Super keys for
  itself; Omarchy's keys now come on top of Default's instead of replacing them. The palette, switcher, activity,
  find bar and dialogs take their keys even while a terminal has the keyboard.
- Glass on Windows: the window sits on Acrylic, the desktop blurred through the toolbar and around the panes; the
  panes keep most of their colour, so what is behind glows through without blotching the text. Settings opens on
  Mica Alt.
- Popovers and dialogs are frosted in both styles, with softer layered shadows and a lighter scrim; dialog buttons
  follow Rex (white on the blue default, red on dark red to close), and the palette's and switcher's search sits in
  the panel's header.
- The Command Palette scrolls only when the selection reaches its edge, one row at a time.
- Settings opens over the middle of the main window, kept on the screen.
- Terminal text: 14 pt by default (13 on macOS) with a roomier 1.25 line. Meslo LG S (Menlo's open take, Apache 2.0)
  ships with Nex and is the default on macOS; Windows keeps Cascadia Mono until NSH's canvas draws bundled fonts
  there (#5661, after 0.9.0).
- Dialogs: the message, then a footer bar with a quiet Cancel (Esc, the default) and the action that ends something
  in solid red; the terminals recede behind them. Popovers, toasts and dialogs no longer blur what is behind them
  off macOS, which left a ghost of their own text on Windows.
- The toolbar's + and ⌄ are one split button.
- Input methods: letters an input method commits as it is switched off are typed at once, not held back and sent
  with the next commit.
- Windows: shells run in the current ConPTY, shipped beside Nex.exe, so Nushell no longer scrolls the screen a line
  per key typed (Windows' own ConPTY misplaces its prompt around the OSC 133 marks).
- Terminal bold is semibold, so bold text no longer smudges; character spacing now moves each character to its cell
  (before, text drifted off the grid, past table borders).
- The session sidebar: every session down the window's left edge, shown by default (Toggle Sidebar, the toolbar's
  stack button), with its tabs, where it is and a status dot; the Session Switcher stays on Ctrl+Shift+K.
- Sessions survive the app's restarts: releases ship nexd beside Nex, and development builds start the one built in
  crates/nexd. The window opens where it was left.
- Omarchy keys on Windows: Super shortcuts (Super+Enter, Super+W, Super+arrows, Super+1…9…) work while Nex is in
  front, taken from the shell with a keyboard hook; Win+Space stays the input method's. The Omarchy keymap follows
  Omarchy's current bindings (Super+Q, Super+O, Super+L, Super+C/V, Super+0, Super+Ctrl/Alt+F).
- Wheel scrolling follows the system's direction (it was reversed on Windows).
- Updates work: releases publish the updater's manifest, signed (nsh.json's updater.publicKey).
- Windows: the window draws its own minimize, maximize and close buttons (Snap Layouts kept), at the toolbar's end
  or in the top-right pane's header with the sidebar open.
- The focused pane stands out on the theme's own ground, the others a step toward the text colour; the focused pane
  keeps its header when headers show on hover.
- Settings opens at Rex's size, 740 × 570.
- Fixed: a first launch could start two sessions.
- Panes dock: drag one by its header (or anywhere with Super held) onto another pane's edge to put it beside it there,
  or onto its middle to swap them; the drop zone slides between edges as the pointer moves.
- Omarchy keys follow Omarchy: Super+F full screen, Super+Alt+F zoom, Super+T new tab, Super+N new session, Super+,
  Settings, Super+A select all, Alt+Tab next pane; the Command Palette keeps its own key. Shortcut labels say Super.
  Settings ▸ Shortcuts can make Super the Windows key or Alt.
- Compact panes run to the window's edges with hairlines between them, as Rex's compact layout.
- The sidebar slides open and closed, and its edge drags it wider or narrower (double-press: back to 260 pt).
- The selected tab and Settings page are a pill of glass, as Rex's; fields, steppers and the back/forward pill share
  the theme's cool greys, and steppers light on hover and press.
- An inactive pane sits a small step lighter (darker in a light theme) in its own hue, not toward grey.
- A pane's title lights on hover: it's what drags the pane. Super-dragging a terminal moves its pane too.
- A pane dragged onto a tab moves into it; dropped on the tab bar's free space (or the sidebar's list), it becomes a
  tab of its own.
- Omarchy: Super+O pops the pane out (zoom) and back; splitting is Super+Enter alone; shortcuts show Super whatever
  key stands in for it.
- Fixed: Toggle Full Screen (F11, Super+F) did nothing.
- The first-launch "Starting a shell…" sits in the window's middle.
- Settings: one search field style; the back/forward pill without its divider; General ends with About.
- Windows: choose the default shell (Settings ▸ Terminal, Choose Default Shell…) and open a tab with any installed
  shell (New Tab with Shell…, or the ⌄ beside + in the toolbar): PowerShell 7, Windows PowerShell, Nushell,
  Command Prompt. macOS and Linux start the login shell.
