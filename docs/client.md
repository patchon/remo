# Using remo-client

This page is a guide to remo-client, the remote desktop app that runs in your
browser tab. It shows how to connect, how to find your way around a session,
and what each setting does.

Setting up the proxy that serves the page is in the
[installation guide](install.md). Everything the client can do is listed in
the [features](features.md), and the browsers and servers it works with are in
the [compatibility documentation](compatibility.md).

## Before you connect

### What you need

- A browser. Chrome, on a computer or on Android, is the one remo is built
  for and tested in. Edge runs the same engine and should work the same.
  Firefox and Safari should work, but are not tested.
- The address of remo, such as `https://remo.example:8443/`, from whoever
  runs the proxy. The page only works over `https://`, or on
  `http://localhost`.
- The remote computer's name, and your user name and password there.

### Connect

1. Open remo's address in your browser, which shows remo's start page.
2. In **Connect to**, type your user name and the computer's name, as
   `alice@desktop.example`.
   - Add the port after a colon if it is not the usual 3389, as
     `alice@desktop.example:3390`.
   - For a Windows domain account, put the domain in front, as
     `EXAMPLE\alice@desktop.example`.
3. Type your password and press **Connect**.

While it connects, the button turns into a spinner, and **Cancel** stops the
attempt. The page never stores your password, but once the session is up,
Chrome and Edge offer to save it in the browser's own password manager, as
they do on any other site.

### When a connection fails

A message under **Connect** says what went wrong and what to try. Its
**Details** link opens the log of the attempt, with every step and the exact
error, which is what to include when you report a problem.

### Saved connections

Each computer you connect to is saved the first time its session starts,
under the computer's name, with its settings and without the password.

- The start page shows your most recent connections as chips, up to six on a
  computer and four on a phone. Click a chip to choose it, then type the
  password.
- **All**, shown once there are more connections than the start page shows,
  opens the full list, where you can rename, delete and search them.
- The dot on a chip picks the connection's colour. The session bar wears
  that colour, so you can tell at a glance which computer a tab shows.

## The settings

The gear next to **Connect** opens the settings window. During a session,
**Settings** on the session bar opens the same window, with the session's
own information added.

- Every change is saved as you make it, with nothing to confirm.
- Each group's heading names whose settings it holds: a connection's name for
  settings that belong to that connection only, or **Every connection** for
  settings of this browser.
- A few settings only take effect when you sign in, such as **Play remote
  audio** and **Domain**. During a session they show their value and **Set
  when you connect**.

### Display

- **Desktop size** offers 1024 × 768, 1280 × 800, 1440 × 900 and 1920 ×
  1080, **Fit to browser window**, which follows the window as you resize
  it, and **Two monitors in this window**, which gives the remote desktop a
  monitor for each half of the window.
- **Use all screens**, offered in Chrome and Edge on a computer with two
  screens, gives the remote desktop both, with a window of its own on the
  second screen.
- **More space**, under the list while Fit is chosen, makes the desktop
  larger than the window and shows it whole, so more fits on it: **A
  little**, **Some** or **More** shrink everything to 80 %, two thirds or
  half. On a phone or tablet it offers **More** alone.
- **Use full resolution** gives a high-resolution screen sharp text. It sends
  more pixels, so turn it off on a slow connection.
- **Sharper shrinking**, on a computer, shrinks a desktop with more space by
  a sharper filter of its own, at the cost of a little more work for the
  graphics card.
- **Decoder** asks the browser for a software or a hardware video decoder.
  The browser decides in the end, and the page falls back to software when
  hardware shows nothing.

### Sound

- **Play remote audio** brings the remote desktop's sound to this browser.
- **Remember the volume** starts each session at the volume and mute you left
  the last one with.
- **Keep sound whole on a shaky connection** buffers a little more when the
  network delivers late, so the sound does not break up.
- **Visualizer** draws the sound as it plays: Glow, Bars, Mountains or None.

### Clipboard

- **Share clipboard** is off until you turn it on, and takes effect at the
  next sign-in.
- **Direction** sends copies both ways, only to the remote desktop, or only
  from it.
- **Sync automatically**, in Chrome and Edge, sends every copy you make on
  this computer to the remote desktop without a key press. The browser asks
  for permission the next time you connect.
- **Largest text** limits a single copy of text to 2, 8 or 32 MiB.
- **Remove control characters**, on by default, keeps the remote desktop from
  slipping hidden commands into text you later paste into a terminal.
- The **Files from the remote desktop** group sets how copied files arrive:
  whether to clear them once saved, whether several files come as one
  archive, and whether that archive is a Zip or a Tar.

### Devices

- **Share camera** and **Share microphone** give the remote desktop this
  computer's camera and microphone. Each is remembered for its connection and
  is off for a new one.
- **Print to this computer** puts a printer named remo on a Windows desktop.
  It is remembered for its connection, and is off for a new one.
  [Printing to this computer](#printing-to-this-computer) describes it.
- **Folder** lets the remote desktop read the files in a folder you choose,
  for this session only. It takes Chrome or Edge, and a Windows or xrdp
  desktop. [Sharing a folder](#sharing-a-folder) describes it.
- **USB devices** shares a device you pick in the browser's own chooser, for
  this session only. It works with Windows, where its settings allow USB
  redirection, and with devices a browser can open.

The folder and the USB devices show only during a session, since they are
picked for each one. Where something cannot be shared, its line says why.

### Keyboard

- **Swap Alt and Meta** is for a Mac keyboard: Cmd works as Alt and Option as
  the Windows key, so the remote desktop's Alt shortcuts sit where a PC
  keyboard has them.
- **Correct the § and < keys**, on a Mac, fixes the two keys macOS swaps on
  keyboards with a key left of Z, as most European ones have.
- **Typing** chooses how keys are sent. The section on
  [typing on a slow connection](#typing-on-a-slow-connection) explains the
  four choices.

### Connection

- **Domain** is the Windows domain to sign in to, when the user name does not
  name one.
- **Open** chooses between the whole desktop and
  [one program](#opening-one-program).
- **Reconnect automatically**, on by default, brings a lost session back by
  itself.
- **Ask before disconnecting** asks before **Disconnect** ends the session.

### Appearance

- **Theme** picks one of six colour themes, and **Light or dark** follows the
  system or sets one.
- The **Session bar** group sets which edge the bar sits on, whether it shows
  who you are connected as, the order of its buttons, and whether it hides.
- **Show the clipboard button** shows it only for files, also for new copies,
  or always.

## The session bar

Once you are connected, the session bar floats over the remote desktop. In
the order it starts with, it holds:

| Button | What it does |
|---|---|
| Signal and name | Who you are connected as. Its four bars show how good the connection is, and turn faint red when it stops answering. |
| Pin | Keeps the bar on screen, or lets it hide while you work. |
| Speaker | The volume and mute. Only in a session that started with sound. |
| Keys | Characters and key combinations your keyboard cannot send to the remote desktop. Not on a phone. |
| Clipboard | What is on the remote clipboard, with files to save or drag out. It shows while there are files, unless Appearance says to show it more often. |
| Devices | Shows while a camera, a microphone, a USB device or a folder is shared, and lights while the remote desktop uses the camera or the microphone. |
| Settings | The settings window, and the session's information. |
| Full screen | Fills the screen, and hands the remote desktop every key. |
| Keyboard | The on-screen keyboard. Only on a phone or tablet. |
| Disconnect | Ends the session. |

You can arrange the bar as you like:

- Drag it by the grip at either end to any edge of the window. The arrow keys
  move it too, while a grip has the focus.
- Drag a button along the bar to put it somewhere else. Alt and an arrow key
  move the focused button. **Order of the buttons** in Appearance puts them
  back.
- Turn on **Hide the session bar** to have it slide away while you work. A
  tab marks where it went, and a click on the tab brings it back. With a line
  or nothing there instead, rest the pointer at that edge.

Reloading the page, going back or closing the tab during a session asks
first, in the browser's own words.

## Keyboard and mouse

### Shortcuts the browser keeps

A browser keeps some shortcuts for itself, such as Ctrl+W to close the tab,
and the computer keeps others, such as the one that switches windows.

- In Chrome and Edge, **Full screen** hands the remote desktop every key,
  those shortcuts included. Hold Esc to leave full screen.
- **Keys** on the bar sends what this computer keeps: Ctrl+Alt+Del, the
  Windows key, Alt+Tab, Alt+F4, Print Screen and Esc.
- **Keys** also types characters your keyboard lacks, and **Type text**
  sends whatever you type into its field. A character the remote desktop's
  keyboard layout lacks, or puts behind a dead key, cannot be typed this
  way.

### On a Mac

- With the clipboard shared, Cmd+C, Cmd+X and Cmd+V reach the remote desktop
  as Ctrl+C, Ctrl+X and Ctrl+V.
- Cmd alone reaches it as the Windows key, unless **Swap Alt and Meta** is on.

### Typing on a slow connection

On a network that pauses, a key's release can arrive late, and some remote
desktops repeat the letter until it does. **Typing** in the Keyboard settings
chooses how keys are sent:

- **Whole key presses**, the default, sends each press and its release
  together, so no pause or dropped connection can repeat a key. A key you
  hold repeats at this computer's pace.
- **As you type** sends each press and release the moment it happens. Choose
  it for games, or anything where a held key matters.
- **Automatic** types as you type, and switches to whole key presses while
  the network is unsteady.
- **When released** holds each key until you let it go, then sends it whole,
  a tenth of a second late.

### The mouse

The pointer reaches the remote desktop whenever it is over it. The mouse's
back and forward buttons go to the remote desktop too, so they never take
the tab away from the session.

## Clipboard and files

Sharing is off until you turn on **Share clipboard** in the Clipboard
settings, and it starts at the next sign-in.

### Text and pictures

- To paste on the remote desktop, copy here as usual, then press Ctrl+V on
  the remote desktop, or Cmd+V on a Mac.
- To bring a copy here, copy on the remote desktop with its copy keys, and it
  is on this computer's clipboard. A copy made with the mouse arrives at your
  next key press or click in the session, since a browser only writes to the
  clipboard after one.
- With **Sync automatically** on, in Chrome and Edge, every copy you make
  here goes to the remote desktop as you make it. On a phone or tablet
  without a keyboard, that is the only way a copy made on it reaches the
  remote desktop.

### Files

- To send files, drop them on the remote desktop. They are pasted into the
  window you last clicked; hold Shift as you drop to paste them where you
  drop them instead. Files copied in your file manager paste the same way.
  Folders cannot be sent, only the files in them.
- To fetch files, copy them on the remote desktop and open the clipboard
  button. Drag them into a folder, in Chrome and Edge, or press **Save**.
  Large copies are saved straight to your Downloads folder.
- A browser cannot put files on this computer's clipboard, so files copied on
  the remote desktop are saved or dragged out rather than pasted.
- To open files over there without copying them first,
  [share their folder](#sharing-a-folder) instead.

Nothing you copy is ever stored or logged.

## Sound, camera and microphone

- Sound plays once the remote desktop has set it up. Windows does that the
  first time something plays, so on a quiet Windows desktop the speaker waits
  until then.
- To share a camera or microphone, turn it on under Devices in the settings.
  The browser asks for permission the first time. The bar's devices mark
  shows while something is shared, and lights while the remote desktop uses
  it.
- A camera's picture and a microphone's sound go only to the remote desktop.
  Neither is ever stored or logged.

## Printing to this computer

A Windows desktop can print to the computer in front of you:

1. Open **Settings** on the session bar, then **Devices**, and turn on
   **Print to this computer**. You can also turn it on before you connect.
2. On the remote desktop, print as usual and choose the printer named
   **remo**. Windows adds a little to the name, as in
   `remo (redirected 2)`.
3. A card in the corner says the print is ready. **Open** shows it in a new
   tab, where your browser prints it on your own printer. **Save** saves it
   as a PDF. The cross drops it.

- Nothing opens or is saved until you press one of them, since any program
  on the remote desktop can print.
- Windows sets the paper size, often US Letter. If you use A4, choose A4 in
  the print dialog.
- Prints wait in the browser until you save or dismiss them, or the session
  ends. One print can be up to 128 MiB, and up to 20 of them, 256 MiB in
  all, can wait.
- It works with Windows 10 and 11, and Windows Server 2016 and later, but
  not in **Use all screens**. xrdp and GNOME Remote Desktop take no printer.

## Sharing a folder

You can open the files in a folder of yours on a Windows or xrdp desktop,
without copying them there first. It takes Chrome or Edge on your side.

1. During a session, open **Settings** on the session bar, then **Devices**,
   and press **Choose** under **Folder**.
2. Pick the folder in the browser's own window, and let the page read it if
   the browser asks.
3. Open it on the remote desktop. The line under **Folder** says its name
   there, at most seven characters of the folder's own.
   - On Windows it is under **This PC**, as `<name> on remo`, and at
     `\\tsclient\<name>`.
   - With xrdp it is in `thinclient_drives` in your home folder.

- It is read-only. Nothing in it can be changed, added or deleted from the
  remote desktop. To get a file back, copy it there with the clipboard
  shared, and save it from the clipboard button.
- While it is shared, every program on the remote desktop can read all of
  it, the folders inside it too, so share a folder that holds only what you
  need there.
- It is shared until you press **Stop** or the session ends. It comes back
  by itself after a lost connection, and is never remembered.
- Many small files over a slow connection take a while, since the remote
  desktop asks for one thing at a time. The clipboard sends such files
  faster.
- It is not available in **Use all screens**, and GNOME Remote Desktop takes
  no folder.

## Opening one program

A connection can open one Windows program instead of the whole desktop. The
program fills the tab, and its menus and dialogs come over it. Microsoft calls
this RemoteApp.

Whoever runs the Windows computer has to allow the program first, and gives it
a name. The [compatibility documentation](compatibility.md#one-program-in-place-of-the-desktop)
shows how.

1. Before you connect, open the settings and then **Connection**.
2. Under **What opens**, choose **One program**.
3. In **Program**, write the name it was given, such as `notepad`.
4. In **Start it with**, write what would follow the program on a command
   line, such as a file to open. You can leave it empty.
5. Connect.

- **When you close the program**, the page says so, and **Start again** opens
  it anew. If you do nothing, Windows disconnects you after about 20 seconds,
  and you are back at the start page.
- **If you disconnect while it is open**, it goes on running. The next time you
  connect, it comes back as you left it, and what is in **Start it with** is
  not used.
- **A minimised program comes back by itself**, since there is no taskbar to
  bring it back from.
- **The session bar works as it does on a desktop**, with the clipboard,
  printing and shared folders.
- **Start it with is stored in this browser** with the connection, so leave
  passwords out of it.
- Each saved connection opens one thing, and a server and user name can only
  be saved once. To open another program there, change the connection.
- It is not available with **Two monitors in this window** or **Use all
  screens**: with those the whole desktop opens. xrdp and GNOME Remote Desktop
  have no single programs.

## On a phone or tablet

A finger works the remote mouse:

| Gesture | What the remote desktop gets |
|---|---|
| Tap | A click |
| Tap twice | A double click |
| Drag | A drag with the left button |
| Press and hold | A right click |
| Tap with two fingers | A right click |
| Pinch | Zooms the picture in and out |
| Drag with two fingers | Moves a zoomed picture, and scrolls |

- **Keyboard** on the bar opens the on-screen keyboard, with a row of extra
  keys over it: Esc, Tab, Ctrl, Alt, the Windows key, the arrows, and Hide.
- As the keyboard opens, the picture moves so that the place you last tapped
  stays in view.
- **Fit to browser window** gives the desktop your screen's shape, and **More
  space** fits twice as much on it, smaller.
- With **Use full resolution** on, the remote desktop draws for your
  screen's pixels, and again for a zoom once you stop pinching, so text stays
  sharp.
- **Pinch to make the desktop smaller**, in Display, lets a pinch shrink the
  desktop to half its size and leave it so.

## When the connection drops

- When nothing arrives for a few seconds, the picture greys and a notice at
  the top of the window says the connection is unstable. It clears as soon as
  the remote desktop answers again.
- With **Reconnect automatically** on, a lost session comes back by itself.
  The page tries eight times over about two minutes, and returns to the
  session you were in, where the remote desktop has kept it.
- On a computer the page keeps trying in a background tab too, once while you
  are away: if the session it brought back is lost again before you look, it
  waits for you. On a phone it waits until you come back to the tab.
- When you come back to the tab, or open the lid of a computer that slept,
  the page checks the connection at once and reconnects within a few seconds
  if it gets no answer.
- When the remote desktop ends the session itself, for example because you
  signed in somewhere else, the start page says why, and the page does not
  reconnect.
- When remo sits behind a sign-in, such as Cloudflare Access, and that
  sign-in runs out, the page says you seem to be signed out of your sign-in
  provider. **Sign in again** opens the sign-in in a small window, and the
  session comes back once you have signed in.

## Seeing what is going on

During a session, the settings window has a Session info group:

- **Details** shows the connection's state, who you are connected as and
  since when, and what happened during the session. Its copy button copies
  the log for a bug report.
- **Statistics** has the numbers: the network, the video, the sound, the
  input and the clipboard.
- **Monitor** draws the last minute of them as live charts.
- **Logs** lists every line of the last attempt and of the session, which
  you can filter by level and copy. **Time of day** shows when each line came
  in place of the time since you pressed Connect.

On a computer, **Pop out** moves these four into a window of their own.

Two parameters in remo's address turn on the browser console's log, or ask
for a video decoder, for one visit. The
[configuration guide](configuration.md#address-parameters-for-remo-client)
describes them.

## What stays in this browser

- Your saved connections and settings, in the browser's local storage for
  remo's address.
- Whether a connection shares the camera and the microphone, which ones, and
  whether it prints to this computer.
- The one program a connection opens, and what it is started with.
- An ID for Remote Desktop licences and the licences themselves, once a
  company's server has asked for one
  ([below](#remote-desktop-licences)).
- Never a password, anything from the clipboard, a camera's picture, a
  microphone's sound, a print, or a shared folder or its files' names, and
  no cookies.

**About** in the settings window says the same, and shows which build of
remo you are running.

### Remote Desktop licences

A company's terminal server may ask for a Remote Desktop licence as you sign
in. remo-client answers by itself, and there is nothing to set. The first
time, it stores a random ID for this browser and the licence it is given, and
shows them again at every sign-in after that.

Clearing the site's data removes both. The next sign-in then uses one more of
the company's licences, and so does each new private window.

If the server has no licence to give, the message under **Connect** says so,
and whoever runs the server can help. They may ask which licence is this
browser's: the first part of `remo.licenses`, in the browser's developer
tools under Application, Local storage, is `id`. Windows lists the same ID as
four numbers after a leading `0800`, so each group of eight digits is written
with its pairs in the opposite order: `6d 68 5b a4` is listed as
`a4 5b 68 6d`, without the spaces.
