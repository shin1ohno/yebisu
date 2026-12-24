import { useState } from "react";
import { postOrder } from "../api/client";
import { type Cart, formatYen, subtotal } from "../cart";
import { t } from "../i18n";

interface Props {
  cart: Cart;
  onDone: (id: string) => void;
}

export function Checkout({ cart, onDone }: Props) {
  const [email, setEmail] = useState("");
  const [error, setError] = useState<string | null>(null);

  async function submit() {
    try {
      const result = await postOrder({ email, lines: cart.lines });
      onDone(result.id);
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <form onSubmit={(e) => { e.preventDefault(); void submit(); }}>
      <p>{t("checkout.subtotal")}: {formatYen(subtotal(cart))}</p>
      <input type="email" value={email} onChange={(e) => setEmail(e.target.value)} />
      {error && <p role="alert">{error}</p>}
      <button type="submit">{t("checkout.submit")}</button>
    </form>
  );
}
