// The charts: bars of calls, made of plain boxes whose height is set with el.style. The scale changes only in steps, so
// a chart does not move with every call: 5, 10, 20, 50, then 100, 200, 500 and on.

const STEPS = [5, 10, 20, 50];
export const MINUTE_MS = 60 * 1000;
export const HOUR_MS = 60 * MINUTE_MS;

// The smallest step of the scale that holds max: 5, 10, 20, 50, then 100, 200, 500, 1000 and on.
export function scaleOf(max) {
  const times = 10 ** Math.max(0, Math.ceil(Math.log10(max / 50)));
  return STEPS.map((step) => step * times).find((value) => value >= max);
}

// Adds the buckets of the counts lines, { at, allowed, denied }, to the slot of the same time.
function fill(slots, lists, size) {
  for (const bucket of lists.flat()) {
    const slot = slots.find((one) => bucket.at >= one.at && bucket.at < one.at + size);
    if (slot !== undefined) {
      slot.allowed += bucket.allowed;
      slot.denied += bucket.denied;
    }
  }
  return slots;
}

const emptySlots = (last, size, n) => Array.from({ length: n }, (_, i) => ({ at: last - (n - 1 - i) * size, allowed: 0, denied: 0 }));

// The last n minutes, the last slot the minute of now: [{ at, allowed, denied }]. Counts of several targets add up.
export const minuteSeries = (lists, now, n) => fill(emptySlots(now - (now % MINUTE_MS), MINUTE_MS, n), lists, MINUTE_MS);

// The last 24 hours, the last slot the local hour of now, as the page process counts them.
export function hourSeries(lists, now) {
  const d = new Date(now);
  const last = now - (d.getMinutes() * MINUTE_MS + d.getSeconds() * 1000 + d.getMilliseconds());
  return fill(emptySlots(last, HOUR_MS, 24), lists, HOUR_MS);
}

// The most calls in one slot.
export const peak = (slots) => Math.max(0, ...slots.map((slot) => slot.allowed + slot.denied));

const pct = (n, scale) => `${(n / scale) * 100}%`;

// One bar for each slot: the denied calls on top of the allowed ones. label gives the text under a slot, or '' for none.
export function bars(slots, scale, label, className = 'chart') {
  return ['div', { class: className, 'data-scale': scale },
    ['div', { class: 'bars' }, ...slots.map((slot) => ['div', { class: 'col' },
      ['div', { class: 'den', style: { height: pct(slot.denied, scale) } }],
      ['div', { class: 'ok', style: { height: pct(slot.allowed, scale) } }]])],
    ['div', { class: 'axis' }, ...slots.map((slot) => ['span', {}, label(slot)])]];
}
