/**
 * Pure string-based Rupee <-> integer paise conversions.
 * Zero floating-point numbers are ever used in parsing or formatting.
 */

export function parseRupeesToPaiseStr(raw: string): string {
  const cleaned = raw.trim().replace(/[₹,\s]/g, '');
  if (!cleaned) {
    throw new Error('Amount cannot be empty');
  }

  let sign = '';
  let unsigned = cleaned;
  if (unsigned.startsWith('-')) {
    sign = '-';
    unsigned = unsigned.slice(1);
  } else if (unsigned.startsWith('+')) {
    unsigned = unsigned.slice(1);
  }

  if (!unsigned) {
    throw new Error('Amount has no digits');
  }

  const parts = unsigned.split('.');
  if (parts.length > 2) {
    throw new Error('Invalid amount format: multiple decimal points');
  }

  const wholeRaw = parts[0] === '' ? '0' : parts[0];
  const fracRaw = parts.length === 2 ? parts[1] : '';

  if (!/^\d+$/.test(wholeRaw)) {
    throw new Error(`Invalid integer digits in amount: "${raw}"`);
  }
  if (fracRaw.length > 2) {
    throw new Error('Amount supports at most 2 decimal places (paise)');
  }
  if (fracRaw.length > 0 && !/^\d+$/.test(fracRaw)) {
    throw new Error(`Invalid fractional digits in amount: "${raw}"`);
  }

  const fracPadded = fracRaw.padEnd(2, '0');
  const combined = (wholeRaw + fracPadded).replace(/^0+(?=\d)/, '');
  if (combined === '0') {
    return '0';
  }
  return sign + combined;
}

function groupIndianDigits(intStr: string): string {
  if (intStr.length <= 3) return intStr;
  const lastThree = intStr.slice(-3);
  const rest = intStr.slice(0, -3);
  const pairs: string[] = [];
  for (let i = rest.length; i > 0; i -= 2) {
    const start = Math.max(0, i - 2);
    pairs.unshift(rest.slice(start, i));
  }
  return `${pairs.join(',')},${lastThree}`;
}

export function formatPaiseToRupees(paiseStr: string): string {
  const trimmed = paiseStr.trim();
  if (!/^-?\d+$/.test(trimmed)) {
    return '₹0.00';
  }
  const negative = trimmed.startsWith('-');
  const digits = (negative ? trimmed.slice(1) : trimmed).replace(/^0+(?=\d)/, '');
  const padded = digits.padStart(3, '0');
  const intPart = padded.slice(0, -2);
  const fracPart = padded.slice(-2);
  return `${negative ? '-' : ''}₹${groupIndianDigits(intPart)}.${fracPart}`;
}

export function formatPaiseForInput(paiseStr: string): string {
  const trimmed = paiseStr.trim();
  if (!/^-?\d+$/.test(trimmed)) return '';
  const negative = trimmed.startsWith('-');
  const digits = (negative ? trimmed.slice(1) : trimmed).replace(/^0+(?=\d)/, '');
  const padded = digits.padStart(3, '0');
  const intPart = padded.slice(0, -2);
  const fracPart = padded.slice(-2);
  return `${negative ? '-' : ''}${intPart}.${fracPart}`;
}
