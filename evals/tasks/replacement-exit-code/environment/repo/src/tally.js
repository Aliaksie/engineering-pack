export function totals(counters) {
  return counters.map(({ name, values }) => ({ name, total: values.reduce((sum, value) => sum + value, 0) }));
}
