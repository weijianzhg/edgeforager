# Private research files

## Attach files to a project

Open any project and choose **Private files → Upload files**. This works for new projects, paused projects and both defaults. Uploading a file doesn’t start a run or change your schedule.

The file panel explains whether the current workflow reads uploads.

- **Scheduled research** can use files on its next scan. Use **Instructions** to tell the analyst what to check. For example, ask it to compare a statement with current prices and flag missing dates.
- **Stored only** means you can attach, replace and remove files. Price monitors, Market Insights, public briefings, provider-only scans and conversation-bound watches skip them. If you change the project to use scheduled research, its analyst can use the existing files.
- **Project chat** cannot open uploads. Only managed local chat can use a saved finding summary from the project.

## Storage and analysis

- Each mandate has its own files, even when mandates share public feeds. Renaming or pausing preserves attachments. A copy starts empty. Uploading the same name replaces the previous version for that mandate. Removing a file or deleting a mandate removes its stored uploads. A scan already in progress keeps its frozen inputs. Saved findings can still contain sensitive details.
- Analyzing uploads requires a managed local model and a local OpenShell gateway. Text and XLSX use the regular analyst image. For PDFs and images, prepare the document image below. A scan with files stops if it cannot use the required local route.
- The analyst receives the files in the same disposable OpenShell B as its mandate and market snapshot. For portfolio verification, a separate offline OpenShell C reads the same frozen workbook. No originals go to public collection, other mandates, automatic studies or terminal studies. File-backed scans use public facts for external alerts and keep analyst prose local. A dashboard reached through a tunnel stores uploads on the machine running EdgeForager.
- Each file can be up to 10 MiB. Each mandate accepts up to 64 files and 40 MiB total. Uploads do not change the saved portfolio, limits, orders or public data feeds.

## Prepare the document image

Use the private analyst build on a host with a local OpenShell gateway. Start with a trusted local model. The additional image needs a local Docker Engine at `/var/run/docker.sock` and internet access during the initial build. Run this from the matching source checkout on the gateway host.

```bash
# For a Docker-backed OpenShell gateway only, set this before building and running
# export EDGEFORAGER_OPENSHELL_DOCKER=1
./deploy/documents.sh
```

The default build installs Poppler and English Tesseract OCR. The built-in reader runs in the Rust guest worker and requires no Python interpreter or Python libraries. To include Python, Pillow and openpyxl for custom analysis, run `./deploy/documents.sh --with-python` instead. Both builds use the same image tag, so the latest build applies to new file studies. This option controls which packages are installed, not which commands the sandbox allows. The base image can contain its own interpreter.

The script builds from the same digest as the WSL agent and sends no checkout or profile files to the build. It leaves the standard OpenClaw image unchanged. For the VM driver it also exports a root filesystem tar into the profile. Allow several GB of disk space. Rebuild the image for security updates. The integration job exercises Linux x86-64 with the Docker driver. The VM archive and native Mac gateway require separate validation.

## Run a separate manual study from the terminal

The terminal library and its linked folder are independent of mandate uploads. Files already in this library stay there. To use one in a scheduled scan, upload it under the intended mandate. Manual studies always use the document image.

```bash
edgeforager files add ~/Downloads/statement.pdf
edgeforager files sync ~/Portfolio
edgeforager files list
edgeforager research --files all --question "Compare the last two closes and separate transfers from P&L."
```

Use `--files ID1,ID2` to pin particular versions from `edgeforager files list --history`. The `all` option uses current files, including new files on the next sync. Every file study refreshes the linked folder first and freezes the selection for all workers and rounds. There is no background daemon. Run `edgeforager files sync` to refresh between studies. A failed sync stops the study and rolls back the refresh.

- Link one dedicated folder outside the profile from the terminal. Only top-level supported files are included. Dotfiles, temporary names starting with a tilde, nested directories and symbolic links are skipped. Multiple hard links and a replaced folder stop sync.
- Changes under the same name retain old versions. Removing a file from the folder removes all its synced versions on the next sync. `edgeforager files disconnect` removes all synced copies and forgets the link. `edgeforager files remove ID` removes a manual upload and its versions. Neither operation changes originals or existing reports and drafts.
- Limit each input to 10 MiB. Each folder and study supports up to 64 documents and 40 MiB. Library storage is limited to 512 versions and 200 MiB of source bytes. Use smaller folders or remove older uploads if necessary.
- Input supports UTF-8 CSV, TSV, TXT, Markdown, JSON, JSONL, XLSX, PDF, PNG and JPEG. Unpack ZIPs separately. The reader returns paged results, exposes formulas as text, never evaluates macros and warns about uncertain OCR. Password-protected workbooks are unsupported. Some damaged or unusually large pages and sheets cannot be read. Missing or unreadable data is not a zero.

## How the analyst reads evidence

The analyst can sample the selected originals and call `/sandbox/agent agent-worker documents list` or `/sandbox/agent agent-worker documents read INDEX` inside OpenShell. The reader verifies the staged file against its manifest and returns bounded JSON. When Python is available, the analyst can also write its own scripts in the isolated workspace. No fixed column schema is required. For an unfamiliar text export, save a UTF-8 copy as `.txt`. Folder sync still accepts only the listed extensions.

The XLSX reader uses the first worksheet by default. Use `--sheet NAME` to select another. It preserves blank rows and cells, reports sheet visibility and reads common Excel date formats. It returns formulas as text and marks missing shared expressions as unavailable. It accepts stored or deflated workbook parts, up to 2,000 entries, 64 MiB uncompressed, one million XML nodes per part and 256 columns. ZIP64, encrypted and macro workbooks are unsupported. Check custom date and number formats against the original.

The reader checks a sample of CSV and TSV records for a consistent comma, semicolon, tab or pipe separator. When the sample is inconclusive it returns physical lines with a warning. The analyst can check `--raw`, override the separator with `--delimiter` or use a custom parser. A table inferred from a sample still needs checking against the source. PDF reads report page counts when available. A page with a searchable header and a scanned table may need another pass with `--ocr`.

### Query a table inside the analyst sandbox

For Excel, CSV and TSV, inspect the file once and ask for only the evidence needed. For example, suppose the first row contains headers, column A is an instrument, B is a category and C is a signed quantity. The analyst can run these commands in OpenShell B.

```bash
/sandbox/agent agent-worker documents inspect 1
/sandbox/agent agent-worker documents query 1 --sheet Inventory --start 2 --count-by B --sign C
/sandbox/agent agent-worker documents query 1 --sheet Inventory --start 2 --filter B=open --select A,C --limit 10
```

- `inspect` reports nonempty row counts including headers, column widths in fields and the first nonempty row as a possible header. Check that assumption. For wide workbooks with `headers_omitted`, inspect one sheet with `--sheet NAME` or use a short `read`.
- `query` uses column letters A through IV and one-based source rows. CSV and TSV rows are logical records, including quoted multiline fields. Omit `--sheet` for text tables. Use `--delimiter` if detection is ambiguous. Start at the first data row to exclude headers. Both query modes skip entirely blank records and support one exact, case-sensitive filter.
- `--select` returns pairs of source row number and selected values. If `more` is true, resume with `--start` set to `next_start`. A page does not establish a total. Use the sheet, column letters and original rows for citations.
- `--count-by` scans all matching rows from the start row, even beyond one page. Each group reports its count and first and last matching rows. Intervening rows can belong to other groups. Optional `--sign` counts positive, negative, zero, missing and unrecognised values separately. The reader leaves formulas unevaluated. A sign alone does not establish the economic meaning of a position.
- Each inspection or query returns at most 4 KiB. Select up to 32 columns or count up to 32 groups. A count that exceeds the limits fails without returning partial totals.

### Independent portfolio verification

When a mandate mentions a portfolio, workbook or positions and has exactly one XLSX attachment, its verification worker gets a read-only copy of those same bytes under a generated name. It checks the digest against the frozen version and runs the Rust reader in a fresh, network-denied OpenShell C. It receives no other attachments or analyst workspace. The analyst can run `/sandbox/agent agent-worker documents portfolio INDEX` in B.

The supported snapshot has one row in **Daily** and matching **Captured (UTC)** and **Book** values on **Accounts** and **Positions**. The first row contains headers. Daily supplies Accounts and Coverage. Accounts supplies Equity (USD). Positions supplies Instrument, Kind (spot or perpetual) and Signed quantity. The verifier checks the account count and preserves row numbers. It handles decimal strings, keeps missing values unknown and never evaluates formulas.

Local review agents compare the analyst's claims with C's independently extracted snapshot time, coverage, account count, rows with unknown USD equity, spot count and positions by symbol, kind and signed direction. The extraction excludes account identifiers, balances, position sizes, notes and filenames. The public feed inventory remains separate. The result establishes what the uploaded snapshot reports, not a live balance or permission to trade.

The automatic check requires unique, visible sheets and a complete read within the reader limits (200 rows and 16,000 bytes per sheet, 4 KiB for the result). Mixed snapshots, an unsupported layout or incomplete reads cannot establish support. Multiple workbooks remain available to the analyst without automatic selection for C.

### Model limits

For managed llama-server models, file analysts request up to 512 reasoning tokens and validators up to 256, each capped at a quarter of the requested completion allowance. Model support for these controls varies. A length cutoff can trigger one direct-answer retry per turn within the original time and 32-request limits. The relay discards the incomplete response before OpenClaw can execute tool calls. It keeps the same inputs and output ceiling. A successful retried turn records `retried_output_limit` in its runtime metadata. Context overflow, network failures, external endpoints and Bedrock do not trigger this retry.

## Trust and interpretation

Files are copied into separate owner-only SQLite databases in `$EDGEFORAGER_HOME/private_files` (default `~/.edgeforager/private_files`). The application does not encrypt them. Use a trusted host, encrypted storage and appropriate backup settings. Originals are staged under generated names in fresh, mandate-specific sandboxes after checking the gateway, policy and network denial. The local library and folder paths are never mounted. Input copies start with read-only permissions. B can run commands, including Python, and its output is untrusted. Resource limits on the reader are not a security boundary for arbitrary agent commands.

In a manual study the analyst can inspect the chosen files, their base names, peer drafts, and up to 180 days of available local warehouse data. File studies exclude historical cutoffs and holdouts. Reader commands, OCR output and raw images are excluded from normal study traces. The private question, source IDs, SHA-256 digests, analyst notes and review persist on the host. Notes can quote sensitive content. OpenShell C checks drafts against the source list without receiving the original files. It cannot independently attest to OCR accuracy or broker balances.

Bedrock is unavailable for file studies. To use a trusted OpenAI-compatible server on loopback, explicitly pass `--trust-local-endpoint` for that manual study. The endpoint may log or forward private content. For a vision-capable endpoint only, add `"vision": true` to its entry in [models.local.json](private-model.md). This allows OpenClaw to read PNG and JPEG images into that model in a document session. External media URLs are rejected. The existing 2 MB message budget still applies. Prefer thumbnails for charts. OCR works without a vision model. A retry of a private review with an external endpoint also requires trust.

## Reproduce the integration test

Use an isolated OpenShell host with the normal agent and document images. Install Pillow, openpyxl and DejaVu Sans on the test host to generate synthetic inputs, independently of the guest image. Only use synthetic fixtures.

```bash
export EDGEFORAGER_FILE_FIXTURES="$(mktemp -d)"
python3 tests/private_files_fixture.py "$EDGEFORAGER_FILE_FIXTURES"
cargo test --locked --bin edgeforager files::reader::tests::synthetic_workbook -- --ignored
cargo test --locked --test analyst private_files_in_openshell -- --ignored --nocapture

# Optional second pass on the isolated test host
./deploy/documents.sh --with-python
EDGEFORAGER_TEST_PYTHON=1 cargo test --locked --test analyst private_files_in_openshell -- --ignored --nocapture
```

The test uses a scripted loopback server to request real OpenClaw tools in OpenShell. It runs the Rust reader with an empty command search path and checks a quoted balance in a semicolon-delimited export, a custom delimiter, hidden sheet dates, spreadsheet formulas, image transport, OCR on PNG, JPEG and a scanned PDF, exclusion of mandate uploads from manual studies, trace privacy, dashboard delivery and review isolation. The second pass also runs a custom Python parser for an unfamiliar text layout. The test does not measure the financial judgment of a trained model.
