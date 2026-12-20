# Picture Browser

Picture Browser is an experimental, fast, lightweight (25.9 MB) image viewer, PDF/DjVu/CBZ/CBR reader, and file browser inspired by ACDSee, XnView, Perfect Viewer, Sumatra PDF, and many others. It can't compete with those apps on features, but it's free, open source, and does everything I need for everyday browsing, quick edits, and batch conversion.

It's written in Rust with egui and built around Windows Explorer integration.

![Picture Browser screenshot](capture.png)

## Features

- **Easy Windows file associations.** Choose **Options > Miscellaneous > Set File Associations…** to make Picture Browser your default for supported images, PDFs, and comics in one step. If any file types still need confirmation, Picture Browser opens the Windows app picker for those types.

### Browse and organize

- Navigate drives and folders with a folder tree, editable path box, and shortcuts to common folders.
- Choose thumbnails, large icons, small icons, list, or details. Customize thumbnail size, labels, colors, and borders, or move the preview pane to the left, middle, or right.
- Sort by name, extension, size, type, date, image properties, or description. Choose which columns to show, filter out non-image files, and toggle hidden files.
- Inspect image dimensions, file size, and dates, including EXIF capture dates when available. Refresh the folder or rebuild thumbnails on demand.
- Rename files in place, create folders, copy and move files, cut and paste through the Windows clipboard, edit folder-local file descriptions, and delete files with optional Recycle Bin use.
- Drag files in from Explorer or out to other applications, open files in their default application, and print images through Windows.

### View and edit

- Open images from the browser, a file dialog, Explorer, or the command line. Choose whether files opened from Explorer reuse an existing window or open a new one.
- Right-click an image and choose **Edit** to open it in an external editor. The menu shows the editor’s executable name once you select one. Change the editor under **Options > Miscellaneous**.
- Right-click an image and choose **Save As** to pick an output format. Set which formats appear under **Options > Right Click**.
- Step through images in a selection or folder. View at actual size, fit to the window, zoom and pan, or switch to full screen.
- When browsing a folder, previous and next also open PDFs and comics in the browser’s sort order. Use **Filter out** under **Options > PDF/CBZ** to skip either type from the image viewer and keep that reader’s own navigation within its type.
- Play animated GIF and WebP images and navigate pages when an image supplies them.
- Copy the displayed image to the clipboard. Rotate it 90° in either direction, flip horizontally or vertically, crop a selected area, resize with optional aspect-ratio locking, or adjust brightness, contrast, gamma, and saturation.
- Undo edits or save them in place. If the source format is read-only, saving opens a Save As dialog. The viewer prompts about unsaved changes when leaving an edited image.

### View PDFs and DjVu documents

- Browse PDFs with thumbnails from their first nonblank page.
- Open a read-only PDF or DjVu (`.djvu`, `.djv`) from the file list, **File > Open**, or the command line. DjVu uses the PDF reader’s toolbar and layout settings.
- Use the toolbar to jump to a page, choose single or double pages, toggle continuous scrolling, and fit pages to the window. Layout and scrolling preferences persist between sessions.
- DjVu pages render at the display size for clearer text. Dual-page spreads align both pages at the same height and preserve each scan’s proportions.
- Enable **Thicken one-bit DjVu text** under **Options > PDF/CBZ > PDF / DjVu** to improve readability on thin black-and-white scans.
- Press **Ctrl+F** to search the document text layer. Matches appear in yellow. Use **Next**, **Previous**, or **F3** to navigate between occurrences.
- Under **Options > PDF/CBZ > PDF / DjVu**, toggle **Show gaps between pages** or enable **Load previous/next** to open the adjacent viewable file in the browser’s sort order when you press an arrow key at the first or last spread.

### Read comics

- Open CBZ (ZIP) and CBR (RAR) archives through the browser, **File > Open**, or the command line. Thumbnails show the cover. Pages sort in natural numeric order, so `page2` comes before `page11`.
- Switch between left-to-right and right-to-left reading from the comic toolbar. Picture Browser remembers the reading direction for each archive.
- Use **Auto dual page** to pair portrait pages while keeping the cover and wide pages single. Toggle **Page shadow** to shade the center of a two-page spread.
- Toggle JPEG deblocking, automatic brightness and contrast, or adaptive sharpening. Sharpening runs at the displayed page size, and all filters leave the archive untouched.
- The viewer preloads fully filtered spreads in both directions for faster page turns.
- Under **Options > PDF/CBZ > Comic Reader**, enable **Load previous/next** to open the adjacent image, PDF, or comic in the same folder. The arrow keys follow the comic’s reading direction.

### Batch convert

- Select images in the browser and open **Tools > Batch Convert**.
- Apply an ordered set of rotate, flip, crop, resize, and color adjustments. Preview the result before converting.
- Save beside the originals or in a different folder. Use a filename pattern with `{Filename}` and `#` for numbering, choose whether to rename, overwrite, or skip existing files, and optionally preserve the original timestamps.
- Monitor progress, cancel the remaining work, and review any per-file errors.

### Formats

- **Viewing:** JPEG, PNG, GIF, BMP, TIFF, Targa, ICO, PNM, WebP, DDS, Radiance HDR, QOI, AVIF, JPEG XL, PCX, and SVG. HEIC/HEIF and PSD depend on Windows codec support.
- **Batch output:** JPEG with adjustable quality, PNG, BMP, TIFF, lossless WebP, Targa, and GIF. You can also keep the original format when it has a supported encoder.

### Preferences and shortcuts

The Options dialog controls browser layout, thumbnail appearance, viewer startup and zoom behavior, window placement, file operations, and tooltips. Preferences persist between sessions. Picture Browser keeps one backup of the previous settings and loads it if the current settings file fails validation. Use **Help > Keyboard** for the in-app shortcut list.

## Download

Download [PictureBrowser.exe](https://github.com/Nitch2024/PictureBrowser/releases/download/v0.2.10/PictureBrowser.exe) for 64-bit Windows (25.9 MB).

## Build and run on Windows

Install the Rust toolchain and the Microsoft C++ Build Tools with the **Desktop development with C++** workload. From the project folder, run:

```powershell
cargo build --locked --release
cargo run --locked --release
```

The release build produces `target\release\PictureBrowser.exe`.

You can also pass an image path directly:

```powershell
cargo run --locked --release -- "C:\Pictures\example.jpg"
```

## License

Picture Browser is released under the [MIT License](LICENSE).
