const fs = require("fs");
const path = require("path");
const Ajv = require("ajv");
const { generateSchema } = require("./generate-schema");

// These languages must be complete. Other languages may miss newer texts: the
// app shows the English text for them.
const COMPLETE_LANGUAGES = ["ja.json"];

const localesDir = path.join(__dirname, "..", "renderer", "locales");
const readLocale = (file) =>
  JSON.parse(fs.readFileSync(path.join(localesDir, file), "utf-8"));

const countTexts = (value) =>
  typeof value === "object" && value !== null
    ? Object.values(value).reduce((sum, item) => sum + countTexts(item), 0)
    : 1;

console.log("Validating language files...");

const base = readLocale("en.json");
const validate = new Ajv({ allErrors: true }).compile(generateSchema(base));
let failed = false;

for (const file of fs.readdirSync(localesDir).sort()) {
  if (!file.endsWith(".json") || file === "en.json") continue;

  const errors = validate(readLocale(file)) ? [] : validate.errors;
  const missing = errors.filter((error) => error.keyword === "required");
  const invalid = errors.filter((error) => error.keyword !== "required");

  if (invalid.length > 0 || (missing.length > 0 && COMPLETE_LANGUAGES.includes(file))) {
    failed = true;
    console.error(`Errors in ${file}:`);
    console.error(errors.map((error) => `  ${error.dataPath} ${error.message}`).join("\n"));
  } else if (missing.length > 0) {
    const count = missing.reduce((sum, error) => {
      const parent = error.dataPath
        .split(".")
        .filter(Boolean)
        .reduce((value, key) => value[key], base);
      return sum + countTexts(parent[error.params.missingProperty]);
    }, 0);
    console.warn(`${file}: ${count} texts are not translated and appear in English.`);
  } else {
    console.log(`${file} is valid.`);
  }
}

if (failed) process.exitCode = 1;
