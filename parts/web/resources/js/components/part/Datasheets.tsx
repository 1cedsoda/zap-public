import { useState } from 'react';

import DocumentPreview from '@/components/DocumentPreview';
import { DatasheetUpload } from '@/components/part/MissingModel';
import { linkClass, secondaryButtonClass } from '@/components/ui';
import { artifactUrl, formatBytes, formatTime } from '@/lib/format';
import type { Datasheet } from '@/types/views';

export default function Datasheets({
    part,
    datasheets,
    url,
}: {
    part: string;
    datasheets: Datasheet[];
    url: string | null;
}) {
    const [open, setOpen] = useState<string | null>(null);
    return (
        <div className="flex flex-col gap-3 rounded-md border border-line bg-panel p-4 text-sm">
            {datasheets.length === 0 && (
                <p className="text-ink-2">
                    {url
                        ? 'The datasheet has not been fetched. It is on the manufacturer’s or distributor’s site.'
                        : 'No datasheet is known for this part.'}
                </p>
            )}
            {datasheets.map((datasheet, i) => (
                <div key={datasheet.hash} className="flex flex-col gap-2">
                    <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
                        <span className="font-medium">
                            {datasheet.own
                                ? 'Your datasheet'
                                : datasheets.length > 1
                                  ? `Datasheet ${i + 1}`
                                  : 'Datasheet'}
                        </span>
                        <span className="text-ink-3">
                            {formatBytes(datasheet.size)}, {datasheet.own ? 'uploaded' : 'fetched'}{' '}
                            {formatTime(datasheet.fetched)}
                            {datasheet.own && ', visible to you alone'}
                        </span>
                        {datasheet.viewable ? (
                            <span className="flex gap-3 sm:ml-auto">
                                <button
                                    type="button"
                                    aria-expanded={open === datasheet.hash}
                                    onClick={() => setOpen(open === datasheet.hash ? null : datasheet.hash)}
                                    className={secondaryButtonClass}
                                >
                                    {open === datasheet.hash ? 'Hide' : 'Read here'}
                                </button>
                                <a href={artifactUrl(datasheet.hash)} className={`self-center ${linkClass}`}>
                                    Open
                                </a>
                            </span>
                        ) : (
                            <span className="text-ink-3">Its licence does not allow showing it here.</span>
                        )}
                    </div>
                    {open === datasheet.hash && <DocumentPreview hash={datasheet.hash} mediaType="application/pdf" />}
                </div>
            ))}
            {url && (
                <a href={url} target="_blank" rel="noreferrer" className={`self-start break-all ${linkClass}`}>
                    Original on {host(url)}
                </a>
            )}
            {datasheets.length === 0 && <DatasheetUpload part={part} />}
        </div>
    );
}

function host(url: string): string {
    try {
        return new URL(url).host;
    } catch {
        return 'the web';
    }
}
