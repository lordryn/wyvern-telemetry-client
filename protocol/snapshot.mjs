export const MAX_UPLOAD_BYTES = 8192;

const snapshotFields = [
  'schema_version', 'sequence', 'source_state',
  'player_health_pct', 'ship_shield_pct', 'ship_state',
];
const receiptFields = ['lease_generation', 'sequence', 'received_at'];
const shipStates = new Set(['on_foot', 'landed', 'in_flight']);

function parseObject(bytes, fields) {
  if (!(bytes instanceof Uint8Array) || bytes.byteLength > MAX_UPLOAD_BYTES) {
    throw new TypeError('Invalid JSON body size');
  }

  const raw = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
  let value;
  try {
    value = JSON.parse(raw);
  } catch {
    throw new TypeError('Invalid JSON body');
  }

  // Both messages are flat and their values are JSON primitives. Inspect their
  // keys before JSON.parse can silently collapse duplicate names.
  const keyTokens = [...raw.matchAll(/"(?:[^"\\]|\\.)*"\s*:/gs)];
  if (value === null || typeof value !== 'object' || Array.isArray(value)
      || keyTokens.length !== fields.length || Object.keys(value).length !== fields.length
      || fields.some((field) => !Object.hasOwn(value, field))) {
    throw new TypeError('Unexpected JSON fields');
  }
  return value;
}

function isCounter(value, minimum) {
  return Number.isSafeInteger(value) && value >= minimum;
}

function isPercentage(value) {
  return value === null || (Number.isFinite(value) && value >= 0 && value <= 100);
}

export function parseSnapshot(bytes) {
  const snapshot = parseObject(bytes, snapshotFields);
  const { schema_version, sequence, source_state, player_health_pct, ship_shield_pct, ship_state } = snapshot;
  if (schema_version !== 1 || !isCounter(sequence, 1)
      || (source_state !== 'available' && source_state !== 'unavailable')
      || !isPercentage(player_health_pct) || !isPercentage(ship_shield_pct)
      || (ship_state !== null && !shipStates.has(ship_state))
      || (source_state === 'unavailable'
        && [player_health_pct, ship_shield_pct, ship_state].some((value) => value !== null))) {
    throw new TypeError('Invalid snapshot values');
  }
  return snapshot;
}

export function parseReceipt(bytes, { leaseGeneration, sequence }) {
  const receipt = parseObject(bytes, receiptFields);
  const timestamp = receipt.received_at;
  const isUtcTimestamp = typeof timestamp === 'string'
    && /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,3})?Z$/.test(timestamp);
  const expectedTimestamp = isUtcTimestamp
    ? timestamp.replace(/(?:\.(\d{1,3}))?Z$/, (_, fraction = '') => '.' + fraction.padEnd(3, '0') + 'Z')
    : null;
  const receivedAt = isUtcTimestamp ? new Date(timestamp) : null;
  if (!isCounter(receipt.lease_generation, 1) || receipt.lease_generation !== leaseGeneration
      || !isCounter(receipt.sequence, 1) || receipt.sequence !== sequence
      || receivedAt === null || !Number.isFinite(receivedAt.getTime())
      || receivedAt.toISOString() !== expectedTimestamp) {
    throw new TypeError('Invalid or mismatched receipt');
  }
  return receipt;
}
