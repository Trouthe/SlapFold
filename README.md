<div align="center">

<img src="ui/logo.svg" width="150" alt="">

# Slapfold

**Turn any picture into a folder icon.**<br>
Free, tiny, and done in three steps.

<img src="docs/hero.png" width="860" alt="Four plain blue folders on the left. On the right, the same folders as stickers: a cat, a game controller, a coffee mug and a cactus.">

</div>

## How it works

<img src="docs/steps.png" alt="Step 1: drop a picture. Step 2: pick a look. Step 3: drop your folder.">

Slapfold cuts out your picture for you and gives it a clean sticker edge. No editing, no settings to learn.

## Make it shine

Click one of the shiny colors and your sticker gets a holographic edge. Leave **Moving** on and it shimmers on your desktop.

<div align="center">
<img src="docs/foil.webp" width="860" alt="Four stickers with shimmering foil edges in rainbow, oil slick, sunset and gold.">
<br><br>
</div>

There are seven foils: Rainbow, Oil slick, Pearl, Gold leaf, Chrome, Sunset and Volt. Press **Adjust** to change the border, shine, glitter and swirl, or to shuffle the pattern.

## The whole app is one window

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/app-dark.png">
  <img src="docs/app-light.png" width="760" alt="The Slapfold window. A cat sticker with a rainbow foil edge, a row of looks below it, and a button that says Put on a folder.">
</picture>
</div>

## Get it

- **Mac:** works today.
- **Windows:** works today, on Windows 10 and 11.
- **Linux:** works today, in the file managers of GNOME, KDE, Cinnamon, MATE and LXQt.

Downloads come later, once everything is finished. Until then you can [build it yourself](#build-it-yourself).

## Questions

**Does it touch the files in my folder?**<br>
No. It adds one hidden icon file, and that's all.

**Is there a faster way?**<br>
Right-click any picture and choose **Make a folder sticker**. On Windows 11 it's under **Show more options**. On Linux it's there in Nemo and Dolphin. In other file managers, choose **Open With**, then **Slapfold**.

**What if something removes my sticker?**<br>
Some clean-up tools do that. Slapfold puts it back when you open it, and moving stickers come back within seconds. If the same one disappears again that day, it stays off, in case you meant it. You can still press **Put back**.

**Do stickers move on Linux?**<br>
On the Cinnamon and MATE desktops, when they run on X11. Other desktops leave no way to do it, so your sticker stands still there, and the window tells you so. On XFCE, your sticker doesn't show on the desktop itself. Its file manager should show it from version 4.22 on, but we haven't been able to try that yet.

**Can I go back?**<br>
Yes. Click the small folder at the top of the window and press **Undo**. If the folder had a different icon before, that one comes back.

**Which pictures work best?**<br>
Logos and drawings on a plain or see-through background get a proper cut-out shape. A busy photo works too, but it keeps its full square with rounded corners. You can use PNG, JPG, WebP, SVG, GIF, BMP and TIFF, and HEIC on a Mac.

**Will moving stickers slow my computer down?**<br>
They are built not to. Twenty of them with the same foil use about 25 MB of memory (40 MB on Linux), and they pause whenever a window covers your desktop. You can also choose 12, 24 or 30 frames per second, or keep them still.

**Why does my sticker stand still inside an open folder?**<br>
Stickers only move on the desktop. Everywhere else you see the same sticker, standing still.

**Why does my Mac ask for permission?**<br>
Slapfold needs to reach the folders you choose. For moving stickers it also asks Finder where your icons are, so each sticker stays on its folder. Click **Allow** when it asks. If you said no by mistake, open System Settings, then Privacy & Security, then Automation, and turn on Finder under Slapfold.

**Does it send my pictures anywhere?**<br>
No. Everything happens on your computer. There is no account and no tracking. When you open Slapfold it asks GitHub whether there is a new version, and it sends nothing else.

**How do I get new versions?**<br>
Slapfold tells you when you open it. Click **Update** and it does the rest. Your stickers stay where they are. If you use the `.deb` on Linux, the button takes you to the download instead.

## Build it yourself

You need [Rust](https://rustup.rs) and [Node.js](https://nodejs.org), plus:

- **Mac:** Apple's command line tools (`xcode-select --install`)
- **Windows:** Microsoft's [C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
- **Linux:** on Ubuntu, Debian or Mint, `sudo apt install build-essential curl file libwebkit2gtk-4.1-dev libssl-dev xdg-utils`. Tauri has a [list for other systems](https://tauri.app/start/prerequisites/#linux).

```sh
git clone https://github.com/Trouthe/SlapFold.git
cd SlapFold
npm install
npm run build
```

The last lines tell you where the result is. On a Mac, drag `Slapfold.app` into your Applications folder. On Windows, run the installer. On Linux, install the `.deb`, or start the `.AppImage`, which runs without installing anything.

<details>
<summary><b>For developers</b></summary>

<br>

Slapfold is written in Rust with a small [Tauri](https://tauri.app) window. The interface is plain HTML, CSS and JavaScript.

| File | What it does |
|---|---|
| `src-tauri/src/art.rs` | Finds the artwork in a picture |
| `src-tauri/src/look.rs` | Draws the sticker, its outline and its shadow |
| `src-tauri/src/foil.rs` | Draws the foil, as a loop with no visible join |
| `src-tauri/src/update.rs` | Offers newer versions when the window opens |
| `src-tauri/src/mac/`, `src-tauri/src/windows/`, `src-tauri/src/linux/` | Folder icons and the desktop player for each system |
| `ui/` | The window |

`npm test` runs the tests. The app can also be used from a terminal:

```sh
slapfold make cat.png icon.png foil        # save an icon as a picture
slapfold set cat.png ~/Desktop/Cats foil 24 # put it on a folder, moving at 24 fps
slapfold undo ~/Desktop/Cats
```

</details>

## License

[MIT](LICENSE). Use it, change it, share it.
