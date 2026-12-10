# What changed in the MISTER PLIS app

## 0.8.2 — 2026-12-10

- **The app keeps following the lab's server after a failed download:** when getting the server's version of MISTER
  PLIS failed for an ordinary reason (the network dropped, a full disk), the app took the newest version of its
  channel instead and stayed on it until the lab's server was updated. Now it keeps the version it has and tries the
  server's again at the next check; only a version GitHub doesn't have is set aside.
- **"Open the lab's server" no longer freezes the app** for up to half a minute while MISTER PLIS is busy or starting.

## 0.8.1 — 2026-12-09

- **Fixed: PDF buttons did nothing** (a note's *PDF*, in the notebook and in the panel on the right, a result's PDF,
  and every other link that opens in a new tab). A part of the app took those clicks to open them in your browser, and
  wasn't allowed to: now they open, as before, in a window of their own (on a Mac with the page's title; closing it
  closes it for good).
- **A version that didn't start isn't tried again and again:** when a new version of MISTER PLIS doesn't start and
  the app goes back to the one before, it now remembers this, instead of installing it again at every start of the app
  and every daily check and waiting up to three minutes each time. It is tried again once the lab's server (or the
  channel) moves on, or when you choose it with *Check for updates…*.
- **Links to other websites open in your browser** instead of taking over the MISTER PLIS window with no way back.
- **Ready for a newer Python in the app:** versions installed with the Python the app had before get their packages
  installed again by themselves, instead of no longer starting (and leaving nothing to go back to).
- **Quitting while MISTER PLIS is still starting** no longer starts the version before on the way out.
- **On a Mac, the app says why it asks for the local network:** the question macOS shows before the app looks for the
  lab's server now gives the reason. Answered *Don't Allow*, the server isn't found by itself (its address can still
  be typed); it can be turned on in System Settings → Privacy & Security → Local Network.
- **Fewer rare failures:** a start whose port another program took at the same moment is tried again on another
  port; a choice made elsewhere while the *Restart now?* question was open is no longer undone; a problem with the
  app's own folder is said in a window instead of the app closing without a word.

## 0.8.0 — 2026-12-08

- **The app updates itself:** a minute after it opens and then once a day, and from *Check for updates…* (the icon's menu, or MISTER PLIS's Settings →
  You → Updates), it looks for a new version of the app on GitHub, downloads it while MISTER PLIS keeps working, checks
  that it was signed with the lab's release key, and asks before installing it (*Install and restart*). MISTER PLIS
  stops for a moment and opens again; nothing on the computer is lost. When MISTER PLIS needs a newer app, the newer
  app is offered at once instead of only asking for an installer. This begins once the releases are signed
  (docs/BUILDING.md); the first version with the key is installed by hand.
- **New versions are looked for a minute after the app opens,** then once a day — of the app and of MISTER PLIS's
  code. Until now the first look came six hours after the start, so a computer that used the app for an hour at a
  time never heard of a new version unless asked.
- **Fixed: on a Mac, MISTER PLIS couldn't be installed from a downloaded app** (*A step of the install failed*, with an
  empty `client-install.log`). The Python the app copies into its folder kept macOS's "downloaded from the internet"
  mark, and macOS killed it as soon as it ran; the mark is now taken away (also from a copy an older app made). When a
  step of the install fails, the log now says how it ended.

## 0.7.0 — 2026-12-04

- **Check for updates from MISTER PLIS's own Settings** (Settings → You → Updates, from MISTER PLIS 0.45.0), on its
  own or with a lab's server: it shows the version running and Stable or Beta, and its button does what the icon's
  menu does. Until now the icon's menu was the only place to ask for a new version. The MISTER PLIS pages may call
  only these two commands of the app (`capabilities/pages.json`).

## 0.6.1 — 2026-12-04

- **Too old to run on its own? The first start's choices come back:** when the version chosen (Stable, for now)
  can't run on its own, the window says so above the two choices again, with Beta picked, instead of only *Try
  again*; until now the choice stayed saved, and only the icon's menu could change it.
- **Quitting while MISTER PLIS is still starting stops it too:** it went on unseen (an older MISTER PLIS on its own
  doesn't stop by itself when the app is gone), and the next start ran a second one beside it, on the same folder.

## 0.6.0 — 2026-12-04

- **MISTER PLIS on its own:** the first start asks the mode as well as Stable / Beta: **with a lab's server** (as
  before: it syncs with the server, you sign in to it) or **on its own** (no lab server, no sign-in; the reagents and
  consumables sync with GitHub, set up in MISTER PLIS's Settings). An app already in use stays with its lab's server
  and isn't asked again.
- **Each mode has its own folder** (`instance/`, `instance-standalone/`): the icon's menu switches (*Use on its own…*
  / *Use with a lab's server…*, after a question), and nothing is lost. On its own the version follows the channel,
  the icon's line is about GitHub ("everything is on GitHub", "3 changes wait for GitHub"…), and there is no link to
  a lab's server.
- A MISTER PLIS too old to run on its own says so, instead of opening: choose Beta, wait for the next Stable, or use
  it with a lab's server.

## 0.5.1 — 2026-12-04

- **PDFs open again, and Excel / CSV files are saved:** the window had no way to open a new one or to save a file, so
  the printed reagent list (and every other PDF) did nothing, and an exported list never arrived. A PDF now opens in a
  window of its own; a file goes to Downloads and is shown there; a link to another site opens in the browser.

## 0.5.0 — 2026-12-03

- **Notifications you choose:** the app shows what MISTER PLIS has for you as the computer's own notifications (macOS,
  Windows, Linux) — jobs back from the lab's server, syncs that worked or stopped, changes that need a look —, as you
  chose them on Settings → You (MISTER PLIS 0.42.0 or newer; with an older one, only jobs back from the server, as
  before). A tool that runs on the computer itself isn't announced.

## 0.4.1 — 2026-12-02

- **Dragging files onto a tool works again:** the window no longer catches dropped files itself (Tauri's own file
  drop), so they reach the page's drop zones, as in a browser.

## 0.4.0 — 2026-12-02

The icon tells the truth, and the app and MISTER PLIS check that they fit:

- **The icon's line says what really waits:** labels for the lab's printer and reagent changes too, not only jobs
  ("3 waiting to be sent"); never "everything synced" while something waits.
- **Away from the lab, calmly:** "away from the lab's server; everything is kept and sent later" instead of an
  error. Another problem (for example an update needed) is shown as "sync stopped: …", no longer as "can't be
  reached". Changes that need a look are counted ("2 changes need a look", with a MISTER PLIS that reports them).
- **Sync now no longer holds up the app:** while a sync runs (up to 30 s), *Quit*, a restart and the icon's status
  answer at once.
- **No Stable / Beta choice while the computer follows the lab's server** (it has no effect then): the two items are
  greyed out under "Versions follow the lab's server".
- **A version of MISTER PLIS that needs a newer app** (it says so in its `/api/version`, `shell_api`) gives way to the
  one before, like a version that doesn't start, and the app asks you to get its newest installer from the lab. It
  isn't downloaded again until the app is updated.
- **The Mac app is signed ad hoc,** so its signature covers its files: a downloaded copy is no longer called *damaged*.
- MISTER PLIS's version footer shows the date of its version (`MISTER_PLIS_COMMIT_DATE`, from GitHub, kept with each
  version).

## 0.3.3 — 2026-12-01

Windows does what the Mac app does:

- **No MISTER PLIS left running unseen on Windows.** There a version's `python.exe` is a launcher that runs the real
  Python as a child of its own; when MISTER PLIS had to be stopped at once (it didn't answer in time when it started,
  or didn't stop within 10 seconds) only the launcher was stopped, and the real one went on, on the same folder, beside
  the next one the app started. The app now stops the whole tree, as it already did on a Mac.
- **A click on the tray icon opens the window on Windows;** a right click opens the menu. (A Mac's menu bar icon still
  opens its menu on a click; the Dock icon opens the window.)
- **A smaller Windows app:** its Python leaves out what MISTER PLIS never uses, as on a Mac (Tk/IDLE, 2to3, its own
  pip): 41 MB instead of 70 MB.
- The setup page leaves room for the window buttons only on a Mac, where the window has no title bar.
- An old version that can't be deleted completely (Windows keeps a file in use) is never taken for an installed one.

## 0.3.2 — 2026-12-01

- The app's log (`instance/logs/client-app-shell.log`) says how long MISTER PLIS took to start and to stop.

## 0.3.1 — 2026-12-01

- **"Restart now" no longer starts MISTER PLIS twice.** The page shown while it restarts started a second copy on the
  same folder; the two then got in each other's way at sync ("HTTP 500").

## 0.3.0 — 2026-12-01

- **The app runs the same version of MISTER PLIS as the lab's server.** Once paired, it installs the commit the server
  runs (MISTER PLIS 0.27.0 tells it at each sync), so updating the server updates every client. The new version is
  downloaded while MISTER PLIS keeps working, then the app asks once before restarting it. Before pairing, or when
  the server runs code GitHub doesn't have, the app follows its channel (stable or beta) as before.
- *Check for updates* installs in the background too, instead of stopping MISTER PLIS first.
- **Updates in seconds, without a second copy of the packages.** When a new version of MISTER PLIS has the same
  `requirements.lock` as one already installed (most updates), its Python environment is taken over from that one
  instead of installed again: on a Mac as copy-on-write clones (about 35 MB on disk instead of 360 MB), elsewhere as
  hard links. A taken-over environment that doesn't start is installed as before.
- What the app does while preparing MISTER PLIS (and why an update didn't install) is kept in
  `logs/client-app-shell.log`; it was shown only in the window before.
- **Called "MISTER PLIS" everywhere,** not by the repository's name: the program inside the app (Activity Monitor,
  Windows' task bar and Task Manager) was `mister-plis-client`. *Start at login* follows the new name by itself.
- **The lab's server is found by itself** on the lab's network (MISTER PLIS 0.28.0, Lab server page).
- **A smaller app: about 70 MB instead of 210 MB on a Mac.** The Python inside it leaves out what MISTER PLIS never
  uses (three copies of the interpreter where one does, libpython, Tk/IDLE, 2to3, its own pip).
- MISTER PLIS stops when the app is gone (crashed, killed, or `tauri dev` stopped), instead of running on unseen beside
  the next one (with MISTER PLIS 0.27.0).

## 0.2.0 — 2026-11-30

- A notification when jobs that ran on the lab's server have come back; the icon's status every 15 seconds.
- "Client" and "server" throughout the docs; no made-up names in them.

## 0.1.0 — 2026-11-29

- The first version: Python inside the app; MISTER PLIS's code from GitHub (stable or beta, chosen at the first
  start), installed beside the version before it and switched back when a new one doesn't start; MISTER PLIS run on
  this computer only (role = "client", a launch secret); the window, and the menu bar / tray icon with *Sync now*,
  *Check for updates*, the channel, *Start at login*, the logs and *Quit*. macOS (universal) and Windows x64.
