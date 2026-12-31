export type Span = { text: string; over: boolean };

// KiCad's names for characters its file format reserves.
const NAMED: Record<string, string> = {
    slash: '/',
    backslash: '\\',
    space: ' ',
    lt: '<',
    gt: '>',
    colon: ':',
    dblquote: '"',
    brace: '{',
    return: ' ',
};

/** KiCad's text markup: `~{RST}` has a bar over it; `_{}` and `^{}` (sub and superscript) are read as plain text. */
export function spans(text: string): Span[] {
    const out: Span[] = [];
    const push = (part: string, over: boolean) => {
        const last = out.at(-1);
        if (last && last.over === over) last.text += part;
        else if (part) out.push({ text: part, over });
    };
    const read = (source: string, over: boolean) => {
        let i = 0;
        while (i < source.length) {
            const mark = '~_^'.includes(source[i]) && source[i + 1] === '{' ? source[i] : null;
            const open = mark ? i + 1 : source[i] === '{' ? i : -1;
            const close = open >= 0 ? closing(source, open) : -1;
            const inner = close >= 0 ? source.slice(open + 1, close) : '';
            if (mark && close >= 0) read(inner, over || mark === '~');
            else if (close >= 0 && NAMED[inner]) push(NAMED[inner], over);
            else {
                push(source[i], over);
                i += 1;
                continue;
            }
            i = close + 1;
        }
    };
    read(text, false);
    return out;
}

function closing(text: string, open: number): number {
    let depth = 0;
    for (let i = open; i < text.length; i++) {
        if (text[i] === '{') depth += 1;
        if (text[i] === '}' && --depth === 0) return i;
    }
    return -1;
}

export function plain(text: string): string {
    return spans(text)
        .map((span) => span.text)
        .join('');
}

/** A pin's name, or nothing for KiCad's `~` ("no name"). */
export function pinName(name: string): string {
    return name === '~' ? '' : name;
}
