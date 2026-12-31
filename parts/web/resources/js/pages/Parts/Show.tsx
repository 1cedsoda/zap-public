import { Deferred, Link, router, usePage } from '@inertiajs/react';
import { useEffect, useRef, useState } from 'react';

import PinProposal from '@/components/PinProposal';
import Alternates from '@/components/part/Alternates';
import Datasheets from '@/components/part/Datasheets';
import DownloadDialog from '@/components/part/DownloadDialog';
import Models, { ModelsLoading } from '@/components/part/Models';
import PackageNote from '@/components/part/Package';
import Offers, { AccountOffers, QuantityField } from '@/components/part/Offers';
import Pins from '@/components/part/Pins';
import Quality from '@/components/part/Quality';
import Specifications from '@/components/part/Specifications';
import { Empty, ErrorNote, Icon, Loading, QualityMark, Section, linkClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import { marks, packageState, promotionText, sourceName } from '@/lib/names';
import type { Outcome } from '@/types/engine';
import type { AlternatesView, ModelsView, OffersView, PartPage } from '@/types/views';

type Props = {
    part: PartPage;
    models?: Outcome<ModelsView>;
    offers?: OffersView;
    alternates?: Outcome<AlternatesView>;
};

/** The tabs of the former page, for links that still name them. */
const MOVED: Record<string, string> = {
    claims: 'claims',
    lineage: 'lineage',
    licence: 'licences',
    symbol: 'symbol',
    footprint: 'footprint',
    '3d': '3d',
};

export default function Show({ part, models, offers, alternates }: Props) {
    const { user } = usePage<{ user: string | null }>().props;
    const [finding, setFinding] = useState<string | null>(null);
    const [marked, setMarked] = useState<string[]>([]);
    const [quantity, setQuantity] = useState(1);
    const drawings = useRef<HTMLDivElement>(null);
    const view = models?.data ?? null;

    useEffect(() => {
        const anchor = window.location.hash.slice(1);
        const moved = MOVED[anchor] ?? (anchor.startsWith('claims-') ? anchor : undefined);
        if (moved) router.visit(`/parts/${part.id}/details#${moved}`, { replace: true });
    }, [part.id]);

    const pick = (pin: string) => {
        setFinding(null);
        setMarked((before) => (before.length === 1 && before[0] === pin ? [] : [pin]));
    };
    const pickInTable = (pin: string) => {
        pick(pin);
        drawings.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    };

    const count = view ? 3 - view.missing.length : 0;
    const failed = view?.quality.items.filter((item) => item.status === 'failed').length ?? 0;

    return (
        <AppLayout title={part.mpn} bare>
            <header className="flex flex-wrap items-start justify-between gap-x-6 gap-y-3">
                <div className="min-w-0 max-w-3xl">
                    <h1 className="text-2xl font-semibold tracking-tight break-words">{part.mpn}</h1>
                    <p className="text-ink-2">{part.manufacturer || 'Manufacturer unknown'}</p>
                    {part.description && <p className="mt-2 text-sm text-ink-2">{part.description}</p>}
                    <p className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-sm text-ink-2">
                        <span>{packageState(part.package).label}</span>
                        {part.category && <span>{part.category}</span>}
                        {failed > 0 ? (
                            <a href="#quality" className="inline-flex items-center gap-1 text-bad hover:underline">
                                <Icon name="cross" />
                                {failed === 1 ? 'One check failed' : `${failed} checks failed`}
                            </a>
                        ) : (
                            part.conflicts === 0 && <QualityMark quality={part.quality} />
                        )}
                        {part.conflicts > 0 && (
                            <Link
                                href={`/parts/${part.id}/details#claims`}
                                className="inline-flex items-center gap-1 text-warn hover:underline"
                            >
                                <Icon name="alert" />
                                {part.conflicts === 1
                                    ? 'One value is disputed'
                                    : `${part.conflicts} values are disputed`}
                            </Link>
                        )}
                    </p>
                    {part.orderables.length > 0 && (
                        <p className="mt-1 flex flex-wrap gap-x-4 gap-y-1 text-sm text-ink-3">
                            {part.orderables.map((orderable) => (
                                <span key={orderable.id} className="break-all">
                                    {sourceName(orderable.connection)} {orderable.sku}
                                </span>
                            ))}
                        </p>
                    )}
                </div>
                <DownloadDialog
                    href={`/parts/${part.id}/download`}
                    formats={view?.formats ?? []}
                    label="Download"
                    title={`Download ${part.mpn}`}
                    missing={view?.missing.map((model) => model.kind)}
                    disabled={count === 0}
                />
            </header>

            <PackageNote view={part.package} />
            {part.promotion && (
                <p className={`rounded-md px-3 py-2 text-sm ${part.promotion.lost ? 'bg-warn-soft' : 'bg-sunken'}`}>
                    {promotionText(part.promotion)}
                </p>
            )}

            <div ref={drawings} className="scroll-mt-4">
                <Deferred
                    data="models"
                    fallback={<ModelsLoading />}
                    rescue={<ErrorNote>The CAD models could not be loaded. Reload the page to try again.</ErrorNote>}
                >
                    {view ? (
                        <Models part={part.id} models={view} marked={marked} onPick={pick} />
                    ) : (
                        <ErrorNote>The CAD models could not be loaded: {models?.error}</ErrorNote>
                    )}
                </Deferred>
            </div>

            <div className="grid gap-x-6 gap-y-8 lg:grid-cols-[minmax(0,1fr)_22rem]">
                <aside className="flex min-w-0 flex-col gap-8 lg:order-last">
                    <Section id="quality" title="Checks">
                        <Deferred
                            data="models"
                            fallback={<Loading label="Checking the models…" />}
                            rescue={<ErrorNote>The checks could not be run.</ErrorNote>}
                        >
                            {view && view.quality.items.length > 0 ? (
                                <Quality
                                    items={view.quality.items}
                                    hasBody={view.bundle.bodies.length > 0}
                                    active={finding}
                                    onSelect={(item) => {
                                        setFinding(item?.id ?? null);
                                        setMarked(item ? marks(item) : []);
                                        if (item)
                                            drawings.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
                                    }}
                                />
                            ) : (
                                <Empty>There is nothing to check until the part has a symbol or a footprint.</Empty>
                            )}
                        </Deferred>
                    </Section>
                    <Section id="more" title="Where this comes from">
                        <ul className="flex flex-col gap-1.5 text-sm">
                            {[
                                ['claims', 'Every value with its sources'],
                                ['symbol', 'Models of the sources compared'],
                                ['licences', 'Licences and notices'],
                                ['lineage', 'How the models were made'],
                            ].map(([anchor, label]) => (
                                <li key={anchor}>
                                    <Link href={`/parts/${part.id}/details#${anchor}`} className={linkClass}>
                                        {label}
                                    </Link>
                                </li>
                            ))}
                        </ul>
                    </Section>
                </aside>

                <div className="flex min-w-0 flex-col gap-8">
                    <Section
                        id="offers"
                        title="Offers"
                        actions={<QuantityField quantity={quantity} onChange={setQuantity} />}
                    >
                        <Deferred
                            data="offers"
                            fallback={<Loading label="Asking the distributors…" />}
                            rescue={<ErrorNote>The offers could not be loaded.</ErrorNote>}
                        >
                            {offers && <Offers view={offers} quantity={quantity} />}
                        </Deferred>
                        <AccountOffers part={part.id} quantity={quantity} signedIn={user !== null} />
                    </Section>
                    <Section id="specifications" title="Specifications">
                        {part.specifications.length > 0 ? (
                            <Specifications part={part.id} specifications={part.specifications} />
                        ) : (
                            <Empty>No source states values for this part.</Empty>
                        )}
                    </Section>
                    <Section id="pins" title="Pins">
                        {part.pin_proposal && (
                            <PinProposal key={part.pin_proposal.claim} part={part.id} proposal={part.pin_proposal} />
                        )}
                        <Deferred
                            data="models"
                            fallback={<Loading label="Loading the pins…" />}
                            rescue={<ErrorNote>The pins could not be loaded.</ErrorNote>}
                        >
                            {view && view.pins.length > 0 ? (
                                <Pins pins={view.pins} marked={marked} onPick={pickInTable} />
                            ) : (
                                !part.pin_proposal && (
                                    <Empty>
                                        The pins are known once the part has a symbol or its datasheet has been read.
                                    </Empty>
                                )
                            )}
                        </Deferred>
                    </Section>
                    <Section id="alternates" title="Alternates">
                        <Alternates related={part.related} alternates={alternates} />
                    </Section>
                    <Section id="documents" title="Datasheet">
                        <Datasheets part={part.id} datasheets={part.datasheets} url={part.datasheet_url} />
                    </Section>
                </div>
            </div>
        </AppLayout>
    );
}
