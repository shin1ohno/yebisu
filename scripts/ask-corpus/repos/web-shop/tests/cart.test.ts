import { describe, expect, it } from "vitest";
import { addLine, formatYen, removeLine, subtotal } from "../src/cart";

const tea = { sku: "TEA-1", name: "煎茶", quantity: 2, unitPrice: 1200 };

describe("cart", () => {
  it("merges the same sku", () => {
    const cart = addLine(addLine({ lines: [] }, tea), tea);
    expect(cart.lines).toHaveLength(1);
    expect(cart.lines[0].quantity).toBe(4);
  });
  it("removes a line", () => {
    expect(removeLine({ lines: [tea] }, "TEA-1").lines).toEqual([]);
  });
  it("sums and formats", () => {
    expect(formatYen(subtotal({ lines: [tea] }))).toBe("¥2,400");
  });
});
