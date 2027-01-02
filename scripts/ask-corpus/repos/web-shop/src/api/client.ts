import { z } from "zod";

const OrderResult = z.object({ id: z.string(), total: z.number() });
export type OrderResult = z.infer<typeof OrderResult>;

const BASE = import.meta.env.VITE_API_URL ?? "http://localhost:8000";

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

export async function postOrder(body: unknown): Promise<OrderResult> {
  const res = await fetch(`${BASE}/orders`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!res.ok) throw new ApiError(res.status, await res.text());
  return OrderResult.parse(await res.json());
}
