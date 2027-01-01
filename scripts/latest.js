// Writes the small file that installed apps read to find out about a newer version.
//   node scripts/latest.js VERSION DOWNLOAD_ADDRESS FILE... > latest.json
const { readFileSync } = require("fs");
const { basename } = require("path");

// Which file each system updates itself with. For Linux, add: [/\.AppImage$/, ["linux-x86_64"]],
const SYSTEMS = [
  [/\.app\.tar\.gz$/, ["darwin-aarch64", "darwin-x86_64"]],
  [/-setup\.exe$/, ["windows-x86_64"]],
];

const [version, address, ...files] = process.argv.slice(2);
const platforms = {};
for (const [ending, systems] of SYSTEMS) {
  const file = files.find((f) => ending.test(f));
  if (!file) {
    // One missing system would quietly stop its updates, so it has to be asked for.
    if (process.env.SOME_SYSTEMS) continue;
    throw new Error(`No file ends like ${ending}`);
  }
  const entry = { url: `${address}/${encodeURIComponent(basename(file))}`, signature: readFileSync(`${file}.sig`, "utf8").trim() };
  for (const s of systems) platforms[s] = entry;
}
console.log(JSON.stringify({ version, pub_date: new Date().toISOString(), platforms }, null, 2));
