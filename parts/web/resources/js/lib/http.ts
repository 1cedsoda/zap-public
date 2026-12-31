/** A JSON request of our own, outside Inertia. The framework reads the CSRF token from its cookie's header. */
export async function requestJson<T>(url: string, body?: unknown): Promise<T> {
    const token = /(?:^|; )XSRF-TOKEN=([^;]*)/.exec(document.cookie)?.[1];
    const response = await fetch(url, {
        method: body === undefined ? 'GET' : 'POST',
        headers: {
            Accept: 'application/json',
            'Content-Type': 'application/json',
            ...(token ? { 'X-XSRF-TOKEN': decodeURIComponent(token) } : {}),
        },
        cache: 'no-store',
        body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (!response.ok) throw new Error(`The server answered with ${response.status}.`);
    return (await response.json()) as T;
}
