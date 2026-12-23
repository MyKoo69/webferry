/* WebFerry Companion MV3 Service Worker — opens the migration page automatically right after Store install. */

const api = typeof browser !== "undefined" ? browser : chrome;

api.runtime.onInstalled.addListener((details) => {
  if (details.reason === "install") {
    api.tabs.create({ url: api.runtime.getURL("popup.html?onboarding=1") });
  }
});
