// A window with one page, for tools/e2e/once-ibus.mjs and ibus-apps.sh: Electron is Chromium, and so are Slack, Obsidian, Discord...
// The page's address is the last argument. No menu, no sandbox (a container), nothing else.
const { app, BrowserWindow, Menu } = require('electron');
app.commandLine.appendSwitch('no-sandbox');
app.whenReady().then(() => {
  Menu.setApplicationMenu(null);
  const w = new BrowserWindow({ width: 1000, height: 700, title: 'Grayling test page', webPreferences: { sandbox: false } });
  w.loadURL(process.argv[process.argv.length - 1]);
});
app.on('window-all-closed', () => app.quit());
