# Embedded market dashboard

The Rust binary includes the browser assets in `rust/demo`. To rebuild after changing the UI, the scanner, the rules or the calendar, use Node 24+ from this directory.

```sh
npm ci --ignore-scripts
npm test
node --test ../*.test.mjs
npm run build
cargo test --locked --test demo
```

Commit the generated assets with their sources. Both dashboard modes run without Node. The browser evaluates the simulated bars using the same rules that the scanner uses for real quotes.

Run `node record.mjs` to preview a draft from a local model using simulated inputs. The script prints JSON and leaves `notes.json` untouched. Review each explanation against its evidence, copy approved wording into `notes.json`, then run `npm test` before rebuilding. The replay test compares the saved observations against every alert through the full loop. It cannot check the quality of the prose.
