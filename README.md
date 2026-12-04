# Kavi Reader

<img src="pics/icon.png" alt="Kavi Reader application icon" width="128">

**Your books, your shelves, your way of reading.**

Kavi Reader is a free, open-source book reader for Android and Linux. Open FB2,
EPUB and PDF books from a local folder, an SMB share or a Calibre Content server.
Choose how the page looks, turn it or scroll, and return to your saved place.
No Kavi account or subscription is required.

## A reader for your own library

- **Local folders and home servers.** Keep several library sources, browse books
  by title, author or folder, and recognize them by their covers. SMB shares can
  use their own network credentials; no cloud-library service is required.
- **Calibre libraries.** Connect to an open or password-protected Calibre Content
  server, choose its library and browse by series, author, publisher, tags,
  format or rating. Dotted tags become nested branches in Tags. Search literal
  substrings of book metadata within the selected section, or search saved
  metadata in the global Read shelf after current access is checked. Controls
  adapt to narrow screens and the software keyboard. Choose an available supported format when opening a book;
  refresh and reconnect without losing its reading position or appearance.
  Long-press a book to delete it and all its formats after confirmation. Server
  permissions are respected; saved reading data is cleared only after confirmed
  deletion, with safe recovery for interrupted operations. Cold opening requires
  the server.
- **An author's series together.** An author's Calibre books are grouped into
  series drawers when verified series membership is available. Open a drawer
  to read volumes in numeric order; books outside a series stay separately
  visible, and authors without series have no empty series section.
- **Pages or scrolling.** Read FB2 and EPUB as flowing text, with one page or a
  two-page spread in paged mode. Android offers a page-curl animation for text
  books; instant and sliding turns are also available.
- **A page that suits you.** Adjust fonts, sizes, spacing and margins. Choose a
  paper color or background image, and keep separate appearance and typography
  choices for FB2 and EPUB books, including an explicit plain-color background.
- **PDF without constant pinching.** Fit visible content instead of the PDF's
  internal paper margins. The page keeps its proportions and your screen-edge
  padding, and the viewing mode is remembered for that book. Pinch to zoom and
  pan when you need a closer look.
- **Orientation on your terms.** Rotate the complete Android reader interface
  by quarter turns from the toolbar, without changing the system rotation lock.
- **Find your place.** Use a text book's table of contents, remembered reading
  position, full-text search in FB2/FB2.zip, and text-layer search in PDFs.
- **Reading controls within reach.** Android has an edge brightness gesture and
  a reading inactivity timeout. The interface is available in English and Russian.

## Formats and current limits

| Format | Reading layout | Search |
| --- | --- | --- |
| FB2 and FB2.zip | Paged or scrolling; one page or a two-page spread | Full-text search |
| EPUB | Paged or scrolling; one page or a two-page spread | Not exposed in the current app |
| PDF | Single fixed page; full-page or content fit; zoom and pan | Available when the file has a text layer |

PDF scans can be displayed and fitted, but the reader does not add OCR to them.
Content fitting uses conservative automatic bounds; an uncertain page stays
whole. The full-page option remains available. Background blending can change
the appearance of colors in PDF artwork.

Book-specific appearance covers paper colors, background images and light/dark
content presentation. FB2 and EPUB can also keep individual fonts, sizes, spacing,
margins and text colors. PDF fit mode is book-specific; reflow typography does not
apply to fixed PDF pages. There is no cross-device synchronization.

## Start reading

1. On Android, install the signed APK from
   [GitHub Releases](https://github.com/andrewsforge/kavi-book-reader/releases).
   For Linux or a local Android build, follow [BUILDING.md](BUILDING.md).
2. Add a local library folder, an SMB source or a Calibre Content server. On
   Android, grant the file-access permission used to browse your chosen folders.
   Protected network sources use their own credentials; no Kavi account is needed.
3. Open a book from the library. Reading position is remembered; the toolbar
   gives access to navigation, rotation and settings.

No sample books or personal libraries are bundled. Use your own files.

## Update on Android

Install the first updater-enabled APK normally from [GitHub Releases](https://github.com/andrewsforge/kavi-book-reader/releases), over the existing project-signed app. An older version without the updater cannot install it automatically. Do not uninstall or clear your data.

Use **Settings → Application updates → Check for updates** even with automatic
checks off. Manual checks respect the short repeat limit and GitHub's rate
limits. When enabled, automatic checks run about once every 24 hours while
Kavi Reader is active, not continuously or in the background. One dialog shows
the available version; nothing downloads without your consent.

Kavi Reader verifies the chosen APK and saves your reading position and settings before handing the update to Android. If Android asks for permission to install from Kavi Reader or shows its own confirmation, follow that screen. Update notifications are optional. If Android closes the app, open Kavi Reader normally to return to your saved place; unattended installation and automatic return are not guaranteed.

## Build and source

The application is written in Rust with Dioxus. Its Rust ebook engine handles
text-book parsing and layout; PDF rendering uses Mozilla PDF.js. This repository
contains release snapshots with the code, runtime assets and build inputs, not
the private development backlog or diagnostic book fixtures.

[BUILDING.md](BUILDING.md) documents the pinned toolchain, Linux build and unsigned
Android packaging. Ordinary release builds omit the optional diagnostic features.
An unsigned APK cannot update an installation signed with another key.

## Report a problem

Open a [GitHub issue](https://github.com/andrewsforge/kavi-book-reader/issues) with
the app version, device/OS, book format and steps to reproduce the problem.
Mention whether the source is local, SMB or Calibre and whether the issue happens in
paged, scrolling or PDF view. Share a small legal example only if you can do so;
do not include passwords, private server addresses or personal library contents.

## License

Project code and artwork are dual-licensed under **MIT OR Apache-2.0**.
See [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE) and [NOTICE](NOTICE).
PDF.js, CMaps, fonts and other dependencies retain their own licenses and notices.

Source: [andrewsforge/kavi-book-reader](https://github.com/andrewsforge/kavi-book-reader).
