import { Link } from '@inertiajs/react';

import { Badge, LicenceBadge, Table, Td, linkClass } from '@/components/ui';
import { artifactUrl, obligationText } from '@/lib/format';
import { artifactName, modelSource, sourceName } from '@/lib/names';
import type { Licence, PartView } from '@/types/engine';

export default function Licences({ part }: { part: PartView }) {
    const sources = new Map<string, Licence>();
    for (const property of part.properties) {
        for (const { claim, licence } of property.claims) sources.set(claim.source.connection, licence);
    }
    const duties = (licence: Licence) =>
        licence.obligations.map(obligationText).join('; ') || <span className="text-ink-3">None</span>;

    return (
        <div className="flex flex-col gap-4">
            {part.artifacts.length > 0 && (
                <Table
                    label="Licences of the models and documents"
                    head={['Model or document', 'Source', 'Licence', 'Conditions', 'Here']}
                >
                    {part.artifacts.map((artifact) => (
                        <tr key={artifact.hash}>
                            <Td>
                                <Link href={artifactUrl(artifact.hash)} className={linkClass}>
                                    {artifactName(artifact.kind)}
                                </Link>
                            </Td>
                            <Td className="text-ink-2">{modelSource(artifact.origin)}</Td>
                            <Td>
                                <LicenceBadge licence={artifact.licence} />
                            </Td>
                            <Td className="min-w-48 text-ink-2">{duties(artifact.licence)}</Td>
                            <Td>{artifact.viewable ? <Badge>Shown</Badge> : <Badge tone="warn">Withheld</Badge>}</Td>
                        </tr>
                    ))}
                </Table>
            )}
            {sources.size > 0 && (
                <Table label="Licences of the values" head={['Values from', 'Licence', 'Conditions']}>
                    {[...sources].map(([source, licence]) => (
                        <tr key={source}>
                            <Td>{sourceName(source)}</Td>
                            <Td>
                                <LicenceBadge licence={licence} />
                            </Td>
                            <Td className="min-w-48 text-ink-2">{duties(licence)}</Td>
                        </tr>
                    ))}
                </Table>
            )}
            {part.notices ? (
                <details className="rounded-md border border-line bg-panel px-4 py-3 text-sm">
                    <summary className="font-medium">Notices to pass on with the files</summary>
                    <pre className="mt-2 max-h-96 overflow-auto text-xs whitespace-pre-wrap text-ink-2">
                        {part.notices}
                    </pre>
                </details>
            ) : (
                <p className="text-sm text-ink-3">No notices have to be passed on.</p>
            )}
        </div>
    );
}
