export class HttpError extends Error {
  constructor(
    public status: number,
    public code: string,
    message: string,
  ) {
    super(message);
  }
}

const hex = (data: Uint8Array) =>
  Array.from(data, (x) => x.toString(16).padStart(2, "0")).join("");

export const digest = async (value: string | ArrayBuffer) =>
  hex(
    new Uint8Array(
      await crypto.subtle.digest(
        "SHA-256",
        typeof value === "string" ? new TextEncoder().encode(value) : value,
      ),
    ),
  );

export const randomToken = () =>
  hex(crypto.getRandomValues(new Uint8Array(32)));
