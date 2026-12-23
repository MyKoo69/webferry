/* Every word shown by the extension, in French and English. */

const TEXT = {
  fr: {
    send: "Envoyer",
    receive: "Recevoir",
    from: "Depuis",
    to: "Vers",
    cookies: "Connexions",
    cookiesHint: "Pour rester connecté à tes comptes",
    prefs: "Préférences",
    prefsHint: "Thèmes, langues, réglages des sites",
    offline: "Données hors ligne",
    offlineHint: "Brouillons et contenus gardés par les sites",
    unsupported: "Pas encore possible entre deux navigateurs de la famille Firefox",
    mainProfile: "principal",
    only: "Seulement certains sites (facultatif)",
    onlyExample: "github.com, claude.ai",

    transfer: "Transférer vers {browser}",
    bringHere: "Faire venir les connexions",
    closeTarget: "Ferme {browser} pour continuer. Ce menu se mettra à jour.",
    receiveHint: "Seules les connexions peuvent arriver pendant que ce navigateur est ouvert.",
    pickSomething: "Coche au moins une chose à emporter.",
    needAccess: "Autorise l’accès aux sites pour emporter leurs connexions.",
    noOther: "Aucun autre navigateur trouvé sur cet ordinateur.",
    replace: "Ce que {browser} contient déjà pour ces sites sera remplacé.",

    running: "Transfert en cours",
    runningText: "Tu peux fermer ce menu, le transfert continue.",
    done: "{browser} est prêt",
    doneText: "Tes sites t’y attendent.",
    receivedText: "Recharge tes onglets pour te retrouver connecté.",
    partial: "Transfert incomplet",
    failed: "Le transfert n’a pas marché",
    empty: "Il n’y avait rien à transférer",
    emptyText: "Aucune donnée ne correspond à ce que tu as choisi.",
    back: "Nouveau transfert",
    cookieCount: { one: "{n} cookie", other: "{n} cookies" },
    siteCount: { one: "{n} site", other: "{n} sites" },
    itemsFailed: { one: "{n} élément laissé de côté", other: "{n} éléments laissés de côté" },
    progress: "{done} sur {total}",
    targetOpen: "{to} est ouvert. Ferme-le, puis recommence.",
    sourceOpen: "{from} est ouvert et bloque ses données. Ferme-le, puis recommence.",
    unexpected: "Erreur inattendue : {detail}",

    setupTitle: "Relie l’extension à WebFerry",
    setupOpen: "Ouvre l’application WebFerry sur ton ordinateur.",
    setupLink: "Clique sur Extension, puis sur Relier.",
    setupWait: "C’est à faire une seule fois. Ce menu avancera tout seul.",
    getApp: "Télécharger WebFerry",
    otherWays: "Sans l’application",
    extensionId: "Identifiant de cette extension",
    command: "Commande à lancer une fois",
    bridge: "Ou connexion manuelle (webferry --bridge)",
    port: "Port",
    token: "Code",
    connect: "Relier",
    httpFailed: "WebFerry ne répond pas. Vérifie le port et le code.",
  },

  en: {
    send: "Send",
    receive: "Receive",
    from: "From",
    to: "To",
    cookies: "Sign-ins",
    cookiesHint: "Stay signed in to your accounts",
    prefs: "Preferences",
    prefsHint: "Themes, languages, site settings",
    offline: "Offline data",
    offlineHint: "Drafts and content saved by sites",
    unsupported: "Not possible yet between two Firefox-based browsers",
    mainProfile: "main",
    only: "Only some sites (optional)",
    onlyExample: "github.com, claude.ai",

    transfer: "Transfer to {browser}",
    bringHere: "Bring sign-ins here",
    closeTarget: "Close {browser} to continue. This menu will update.",
    receiveHint: "Only sign-ins can arrive while this browser is open.",
    pickSomething: "Select at least one thing to bring.",
    needAccess: "Allow access to sites to bring their sign-ins.",
    noOther: "No other browser found on this computer.",
    replace: "What {browser} already has for these sites will be replaced.",

    running: "Transferring",
    runningText: "You can close this menu, the transfer goes on.",
    done: "{browser} is ready",
    doneText: "Your sites are waiting for you.",
    receivedText: "Reload your tabs to find yourself signed in.",
    partial: "Transfer incomplete",
    failed: "The transfer didn’t work",
    empty: "There was nothing to transfer",
    emptyText: "No data matches what you selected.",
    back: "New transfer",
    cookieCount: { one: "{n} cookie", other: "{n} cookies" },
    siteCount: { one: "{n} site", other: "{n} sites" },
    itemsFailed: { one: "{n} item left behind", other: "{n} items left behind" },
    progress: "{done} of {total}",
    targetOpen: "{to} is open. Close it, then try again.",
    sourceOpen: "{from} is open and holds its data. Close it, then try again.",
    unexpected: "Unexpected error: {detail}",

    setupTitle: "Link the extension to WebFerry",
    setupOpen: "Open the WebFerry app on your computer.",
    setupLink: "Click Extension, then Link.",
    setupWait: "You only do this once. This menu will move on by itself.",
    getApp: "Download WebFerry",
    otherWays: "Without the app",
    extensionId: "ID of this extension",
    command: "Command to run once",
    bridge: "Or manual connection (webferry --bridge)",
    port: "Port",
    token: "Code",
    connect: "Link",
    httpFailed: "WebFerry isn’t answering. Check the port and the code.",
  },
};

const language = navigator.language.startsWith("fr") ? "fr" : "en";
document.documentElement.lang = language;

/** t("siteCount", { n: 12 }) picks the plural form and fills the blanks. */
function t(key, values = {}) {
  let text = TEXT[language][key];
  if (typeof text === "object") {
    text = text[new Intl.PluralRules(language).select(values.n)] ?? text.other;
  }
  return text.replace(/\{(\w+)\}/g, (_, name) => {
    const value = values[name];
    return typeof value === "number" ? value.toLocaleString(language) : value;
  });
}
