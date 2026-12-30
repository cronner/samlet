// Referenceudgave (JavaScript) af Samlets lille kerne.
// Den bliver portet til Rust med rust-anything (record, diff, gate).

const FANER = ["youtube", "twitch", "whatsapp", "messenger", "gmail", "kalender"];

const NAVNE = {
  youtube: "YouTube",
  twitch: "Twitch",
  whatsapp: "WhatsApp",
  messenger: "Messenger",
  gmail: "Gmail",
  kalender: "Kalender",
};

/** Oversætter et fane-navn fra kommandolinjen eller miljøet til en fane. */
export function fanNoegle(tekst) {
  if (typeof tekst !== "string") return null;
  const k = tekst.trim().toLowerCase();
  if (k === "youtube" || k === "yt") return "youtube";
  if (k === "twitch") return "twitch";
  if (k === "whatsapp" || k === "wa") return "whatsapp";
  if (k === "messenger" || k === "fb") return "messenger";
  if (k === "gmail" || k === "mail") return "gmail";
  if (k === "kalender" || k === "calendar") return "kalender";
  return null;
}

/** Den danske visningstekst for en fane (eller "Samlet", hvis fanen er ukendt). */
export function faneTitel(fane) {
  return Object.prototype.hasOwnProperty.call(NAVNE, fane) ? NAVNE[fane] : "Samlet";
}

/** Linjeteksten i vinduets titellinje: "Samlet · <fane>". */
export function vinduestitel(fane) {
  return "Samlet · " + faneTitel(fane);
}

/** Link fra en notifikation: gmailrs:, whatsapprs: eller gcalrs: (store/små bogstaver). */
export function linkFane(link) {
  if (typeof link !== "string") return null;
  const l = link.toLowerCase();
  if (l.startsWith("gmailrs:")) return "gmail";
  if (l.startsWith("whatsapprs:")) return "whatsapp";
  if (l.startsWith("gcalrs:")) return "kalender";
  return null;
}

/** Kun Gmail-links skal videregives til Gmail-appens egen link-behandler. */
export function linkTilGmail(link) {
  return linkFane(link) === "gmail";
}

/**
 * Læser kommandolinjen og miljøet og afgør, hvad programmet skal gøre.
 * kind: "baggrund-gmail" | "baggrund-kalender" | "samlet"
 * link: det første link (ellers null); fane: den valgte fane (ellers "youtube").
 */
export function parseArgs(args, envFane) {
  const liste = Array.isArray(args) ? args.filter((a) => typeof a === "string") : [];

  // Gmail og Kalenders små baggrundshjælpere går forud for alt andet.
  if (liste.some((a) => a === "--background-gmail")) {
    return { kind: "baggrund-gmail", fane: "youtube", link: null };
  }
  if (liste.some((a) => a === "--background-calendar")) {
    return { kind: "baggrund-kalender", fane: "youtube", link: null };
  }

  let link = null;
  for (const a of liste) {
    if (linkFane(a) !== null) {
      link = a;
      break;
    }
  }

  // Først --fane/--app i argumenterne, ellers SAMLET_FANE fra miljøet.
  let fane = null;
  for (let i = 0; i < liste.length; i++) {
    const a = liste[i];
    if (a === "--fane" || a === "--app") {
      const næste = i + 1 < liste.length ? fanNoegle(liste[i + 1]) : null;
      i++;
      if (næste !== null) {
        fane = næste;
        break;
      }
    } else if (a.startsWith("--fane=")) {
      const k = fanNoegle(a.slice("--fane=".length));
      if (k !== null) {
        fane = k;
        break;
      }
    }
  }
  if (fane === null) fane = fanNoegle(envFane);
  if (fane === null) fane = "youtube";

  // Et notifikationslink bestemmer fanen.
  const fraLink = linkFane(link);
  if (fraLink !== null) fane = fraLink;

  return { kind: "samlet", fane, link };
}

/** Antal faner (bruges af skallen til at slå fane-nummer op). */
export function antalFaner() {
  return FANER.length;
}

/** Faneens nummer i venstrebjælken (0 = YouTube … 5 = Kalender), eller -1. */
export function faneNummer(fane) {
  return FANER.indexOf(fane);
}
