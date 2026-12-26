const MB = 1_000_000;

// Biggest file each app takes on a free account.
export const targets = [
  { name: "Discord", limit: 20 * MB },
  { name: "Messenger", limit: 100 * MB },
  { name: "WhatsApp", limit: 64 * MB },
  // Gmail allows 25 MB, but attachments grow by about a third when they are sent.
  { name: "Gmail", limit: 18 * MB },
];
