// The leak check of the web page: what the page sent is read as JSON lines, and each word of the inventory (a host, an
// address, a host:port, a user) is looked for in every text of every object, at any depth. Two things are left out, and
// nothing else: the command of a log item that is exactly the statement the agent typed itself (the page shows an
// agent's text as typed), and the kind labels. A word that is found comes with the smallest object that holds it.

const boundary = (word) => new RegExp(`(^|[^A-Za-z0-9_.-])${word.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}($|[^A-Za-z0-9_-])`);

const isObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);

// A copy of the value with the allowed texts blanked: a command equal to typed in an object whose t is log, and the value of every key kind.
function blank(value, typed) {
  if (Array.isArray(value)) return value.map((item) => blank(item, typed));
  if (!isObject(value)) return value;
  const copy = {};
  for (const [key, item] of Object.entries(value)) {
    if (key === 'kind' && typeof item === 'string') copy[key] = '';
    else if (key === 'command' && value.t === 'log' && item === typed) copy[key] = '';
    else copy[key] = blank(item, typed);
  }
  return copy;
}

// The smallest objects, as text, that hold the word in one of their own texts. A line that is no JSON is one text.
function holders(value, test, out) {
  if (typeof value === 'string') {
    if (test(value)) out.push(value);
  } else if (Array.isArray(value)) {
    value.forEach((item) => holders(item, test, out));
  } else if (isObject(value)) {
    const found = [];
    for (const item of Object.values(value)) {
      if (isObject(item) || Array.isArray(item)) holders(item, test, out);
      else if (typeof item === 'string' && test(item)) found.push(item);
      else if (typeof item === 'number' && test(String(item))) found.push(String(item));
    }
    if (found.length > 0) out.push(JSON.stringify(value));
  }
  return out;
}

const clipText = (text, size) => (text.length > size ? `${text.slice(0, size)}...` : text);

// For each word that the stream holds: { word, objects }, objects being at most 3 of the smallest holders, 400 characters each.
export function leaksIn(sent, words, typed) {
  const rows = sent.split('\n').filter(Boolean).map((row) => {
    try {
      return blank(JSON.parse(row), typed);
    } catch {
      return row;
    }
  });
  return words.flatMap((word) => {
    const test = (text) => boundary(word).test(text);
    const objects = rows.flatMap((row) => holders(row, test, []));
    return objects.length === 0 ? [] : [{ word, objects: objects.slice(0, 3).map((text) => clipText(text, 400)) }];
  });
}
