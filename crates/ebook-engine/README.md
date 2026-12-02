# ebook-engine

The Rust engine used by Kavi Reader parses ebook containers into a document model
and prepares immutable source indexes, styles, pagination and navigation data.
The application supplies platform/WebView measurements and presents the output;
the engine does not provide an independent pixel-rasterization application.

Modules include `book`, `formats`, `dom`, `source`, `style`, `linebreak`,
`paginate`, `locator`, `html` and `search`. Format parsers exist for FB2, FB3,
EPUB, TXT and Markdown; parser availability does not imply that the application's
automatic format detection exposes every parser.

Literal Unicode search operates on immutable source indexes with ICU4X 2.3.0
word boundaries, independent of the book's declared language. It maps retained
matches back to source ranges for destination resolution by the reader.

See the repository's BUILDING.md for the supported application build path.
The engine is licensed under MIT OR Apache-2.0; dependencies retain their own
licenses and notices. No demonstration executable or book fixtures are bundled.
