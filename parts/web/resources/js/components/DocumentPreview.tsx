import { secondaryButtonClass } from '@/components/ui';
import { rawUrl } from '@/lib/format';

/** A document's bytes as the browser shows them: PDFs in its viewer at a page, images inline. */
export default function DocumentPreview({ hash, mediaType, page }: { hash: string; mediaType: string; page?: number }) {
    if (mediaType.startsWith('image/')) {
        return <img src={rawUrl(hash)} alt="The document" className="max-w-full rounded border border-line" />;
    }
    if (mediaType === 'application/pdf') {
        return (
            <iframe
                title="The document"
                src={`${rawUrl(hash)}${page ? `#page=${page}` : ''}`}
                className="h-[80vh] w-full rounded border border-line"
            />
        );
    }
    if (mediaType.startsWith('text/') || mediaType === 'application/json') {
        return (
            <iframe
                title="The document"
                src={rawUrl(hash)}
                className="h-96 w-full rounded border border-line bg-white"
            />
        );
    }
    return (
        <a href={rawUrl(hash, true)} className={`${secondaryButtonClass} self-start`}>
            Download the file
        </a>
    );
}
