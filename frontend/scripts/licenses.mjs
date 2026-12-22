// Collects the licenses of everything the installer contains: Rust and npm packages, bundled fonts, and Microsoft's
// WebView2 loader. The build runs this each time, so the list cannot fall behind the dependencies.
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const SCRIPTS = dirname(fileURLToPath(import.meta.url));
const FRONTEND = dirname(SCRIPTS);
const PYTHON_VERSION = join(FRONTEND, "../backend/fontripper");
const OUTPUT = join(FRONTEND, "src-tauri/gen/third-party-licenses.txt");
const LICENSE_FILE = /^(licen[cs]e|copying|unlicense|notice|copyright)/i;

const read = (...path) => readFileSync(join(...path), "utf8").replaceAll("\r\n", "\n").trim();

function licenseFiles(folder) {
  return readdirSync(folder, { withFileTypes: true })
    .filter((entry) => entry.isFile() && LICENSE_FILE.test(entry.name))
    .map((entry) => read(folder, entry.name));
}

function rustPackages() {
  const args = ["metadata", "--format-version=1", "--locked", "--filter-platform=x86_64-pc-windows-msvc"];
  const metadata = JSON.parse(
    execFileSync("cargo", args, { cwd: join(FRONTEND, "src-tauri"), maxBuffer: 2 ** 28, encoding: "utf8" }),
  );
  const packages = new Map(metadata.packages.map((item) => [item.id, item]));
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));

  // Build and test dependencies are not part of the app.
  const included = new Set([metadata.resolve.root]);
  for (const id of included) {
    for (const { pkg, dep_kinds } of nodes.get(id).deps) {
      if (dep_kinds.some(({ kind }) => kind === null)) included.add(pkg);
    }
  }
  return [...included]
    .map((id) => packages.get(id))
    .filter(({ source }) => source !== null)
    .map((item) => ({ ...item, texts: licenseFiles(dirname(item.manifest_path)) }));
}

/** Some packages name a license but leave out its text. */
function addMissingTexts(packages) {
  const withText = packages.filter(({ texts }) => texts.length > 0);
  const choices = ({ license }) => license.split(/ OR | ?\/ ?/).sort().join();
  for (const item of packages.filter(({ texts }) => texts.length === 0)) {
    // One repository can hold packages under different licenses.
    const sibling = withText.find(
      (other) => other.repository && other.repository === item.repository && choices(other) === choices(item),
    );
    if (sibling) {
      item.texts = sibling.texts;
    } else if (/\bMIT\b/.test(item.license)) {
      const holders = item.authors.map((author) => author.replace(/\s*<.*>/, "")).join(", ");
      item.texts = [`Copyright (c) ${holders || `the ${item.name} authors`}\n\n${read(SCRIPTS, "license-texts/MIT.txt")}`];
    } else if (item.license === "Apache-2.0") {
      item.texts = [read(PYTHON_VERSION, "licensing/texts/Apache-2.0.txt")];
    } else {
      item.texts = withText.find(({ license }) => license === item.license)?.texts;
      if (!item.texts) throw new Error(`No license text found for ${item.name} (${item.license}).`);
    }
  }
}

function npmPackages() {
  const { packages } = JSON.parse(read(FRONTEND, "package-lock.json"));
  return Object.entries(packages)
    .filter(([path, { dev, optional, peer }]) => path && !dev && !optional && !peer)
    .map(([path, { version, license }]) => {
      const name = path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length);
      const texts = licenseFiles(join(FRONTEND, path));
      if (texts.length === 0) throw new Error(`No license text found for ${name}.`);
      return { name, version, license, repository: `https://www.npmjs.com/package/${name}`, texts };
    });
}

function fonts() {
  const licenses = join(PYTHON_VERSION, "catalog/licenses");
  return JSON.parse(read(PYTHON_VERSION, "catalog/catalog.json")).map((font) => ({
    name: font.family,
    version: "font",
    license: font.license,
    repository: font.source_url,
    texts: licenseFiles(join(licenses, font.id)),
  }));
}

const rust = rustPackages();
addMissingTexts(rust);
const webview = {
  name: "Microsoft Edge WebView2 loader",
  version: "",
  license: "BSD-3-Clause",
  repository: "https://www.nuget.org/packages/Microsoft.Web.WebView2",
  texts: [read(SCRIPTS, "license-texts/WebView2-loader.txt")],
};

const users = new Map();
for (const item of [...fonts(), ...npmPackages(), webview, ...rust]) {
  const line = [`${item.name} ${item.version}`.trim(), item.license, item.repository].filter(Boolean).join(", ");
  for (const text of item.texts) {
    // Copies of one license often differ only in their line breaks.
    const key = text.replace(/\s+/g, " ");
    if (!users.has(key)) users.set(key, { text, lines: new Set() });
    users.get(key).lines.add(line);
  }
}

const rule = "=".repeat(80);
const sections = [...users.values()].map(({ text, lines }) => `${rule}\n${[...lines].join("\n")}\n${rule}\n\n${text}\n`);
const intro = "FontRipper contains the fonts and software below. Each list is followed by the license that applies to it.\n";
mkdirSync(dirname(OUTPUT), { recursive: true });
writeFileSync(OUTPUT, [intro, ...sections].join("\n").replaceAll("\n", "\r\n"));
