type Reading = { input?: number; output?: number };

export function count(n?: Reading) {
  if (n?.input == null || n.output == null) return null;
  if (![n.input, n.output].every(v => Number.isSafeInteger(v) && v >= 0)) return null;
  const total = n.input + n.output;
  return Number.isSafeInteger(total) ? total : null;
}

// Only device totals go into the denominator. The local profile is part of this PC.
export function deviceTotals(rows: { usage?: Reading }[]) {
  const values = rows.map(row => count(row.usage));
  const total = values.reduce<number>((sum, n) => sum + (n ?? 0), 0);
  return {
    total: values.some(n => n !== null) ? total : null,
    shares: values.map(n => n === null ? null : total ? 100 * n / total : 0),
  };
}
