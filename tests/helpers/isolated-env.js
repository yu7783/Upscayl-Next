// The command line tool keeps its output index in the userData folder. Tests
// must not write into the developer's real one.
const path = require("node:path");

/** Environment for a CLI run whose userData folder lies below `dir`. */
module.exports = function isolatedEnv(dir, extra = {}) {
  const home = path.join(dir, "home");
  return {
    ...process.env,
    APPDATA: path.join(home, "AppData", "Roaming"),
    XDG_CONFIG_HOME: path.join(home, ".config"),
    // macOS keeps it below the home folder.
    HOME: home,
    USERPROFILE: home,
    ...extra,
  };
};
