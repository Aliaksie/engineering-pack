// Tax rates by region, as configured for this deployment.
const RATES = { DE: 0.19, FR: 0.2, NL: 0.21, 'US-OR': 0 };

export function taxRate(region) {
  if (!(region in RATES)) throw new Error(`no tax rate for region ${region}`);
  return RATES[region];
}
