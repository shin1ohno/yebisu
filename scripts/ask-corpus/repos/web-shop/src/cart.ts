export interface CartLine {
  sku: string;
  name: string;
  quantity: number;
  unitPrice: number;
}

export interface Cart {
  lines: CartLine[];
  coupon?: string;
}

export const MAX_QUANTITY = 99;

export function addLine(cart: Cart, line: CartLine): Cart {
  const at = cart.lines.findIndex((l) => l.sku === line.sku);
  if (at < 0) return { ...cart, lines: [...cart.lines, line] };
  const lines = cart.lines.slice();
  lines[at] = { ...lines[at], quantity: lines[at].quantity + line.quantity };
  return { ...cart, lines };
}

export function removeLine(cart: Cart, sku: string): Cart {
  return { ...cart, lines: cart.lines.filter((l) => l.sku !== sku) };
}

export function subtotal(cart: Cart): number {
  return cart.lines.reduce((sum, l) => sum + l.quantity * l.unitPrice, 0);
}

export function formatYen(value: number): string {
  return `¥${value.toLocaleString("ja-JP")}`;
}
