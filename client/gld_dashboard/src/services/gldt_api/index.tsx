import axios from "axios";
import { GLDT_API_BASE_URL } from "@constants";

const instance = axios.create({
  baseURL: GLDT_API_BASE_URL,
});

// Latest gold price in USD per gram. The endpoint answers with a bare number.
export const fetch_gold_price = async (): Promise<number> => {
  const { data } = await instance.get(`/tokens/gold/price/latest`);
  if (typeof data !== "number" || !Number.isFinite(data)) {
    throw new Error(`Unexpected gold price: ${JSON.stringify(data)}`);
  }
  return data;
};

// USD value of one GLDT from the live gold spot price (100 GLDT are backed by
// one gram of gold).
export const fetch_gldt_gold_value_usd = async (): Promise<number> => {
  const { data } = await instance.get(`/tokens/GOLD/price/live`);
  const value = data?.usd_per_gldt;
  if (typeof value !== "number" || !Number.isFinite(value) || value <= 0) {
    throw new Error(`Unexpected GLDT gold value: ${JSON.stringify(data)}`);
  }
  return value;
};

export type PriceHistorySymbol = "ICP" | "GOLDAO" | "OGY" | "WTN";

// Latest daily USD price of a token from its price history. A token that
// stopped trading keeps the price of its last trading day: GOLDAO and WTN only
// trade on ICPSwap, so their history ends when ICPSwap halts swaps.
export const fetch_latest_price_usd = async (
  symbol: PriceHistorySymbol
): Promise<number> => {
  const { data } = await instance.get(`/tokens/${symbol}/price/history`);
  const points = Array.isArray(data) ? (data as unknown[]) : [];
  let latest: { date: string; price: number } | undefined;
  for (const point of points) {
    const { date, price } = (point ?? {}) as {
      date?: unknown;
      price?: unknown;
    };
    if (typeof date !== "string" || typeof price !== "number") continue;
    if (!Number.isFinite(price) || price <= 0) continue;
    if (!latest || date > latest.date) latest = { date, price };
  }
  if (!latest) {
    throw new Error(`No ${symbol} price in the price history`);
  }
  return latest.price;
};
