import { pinName, spans } from './markup';

/** KiCad's text markup inside an SVG `<text>`. */
export function SvgMarkup({ text }: { text: string }) {
    return spans(text).map((span, i) => (
        <tspan key={i} textDecoration={span.over ? 'overline' : undefined}>
            {span.text}
        </tspan>
    ));
}

/** The same in HTML, for tables of pins. */
export function PinName({ name }: { name: string }) {
    return spans(pinName(name)).map((span, i) =>
        span.over ? (
            <span key={i} className="overline" title={`${span.text}, active low`}>
                {span.text}
            </span>
        ) : (
            <span key={i}>{span.text}</span>
        ),
    );
}
