import { Form, router } from '@inertiajs/react';
import { useState } from 'react';

import { Badge, Field, buttonClass, inputClass, linkClass, secondaryButtonClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';
import type { Distributor, DistributorField } from '@/types/views';

export default function Index({ distributors, shops }: { distributors: Distributor[]; shops: string[] }) {
    return (
        <AppLayout
            title="Distributor accounts"
            intro="These distributors show their prices and stock to their own customers only. With your key, a part’s page asks them for you. The answers are never stored, and nobody else sees them."
        >
            <ul className="grid items-start gap-4 lg:grid-cols-3">
                {distributors.map((distributor) => (
                    <li key={distributor.id}>
                        <Account distributor={distributor} shops={shops} />
                    </li>
                ))}
            </ul>
        </AppLayout>
    );
}

function Account({ distributor, shops }: { distributor: Distributor; shops: string[] }) {
    const { id, name, connected, fields, keys_at } = distributor;
    const [editing, setEditing] = useState(false);
    const remove = () => window.confirm(`Delete your key for ${name}?`) && router.delete(`/accounts/${id}`);
    return (
        <section aria-label={name} className="flex flex-col gap-3 rounded-md border border-line bg-panel p-4 text-sm">
            <div className="flex items-center justify-between gap-3">
                <h2 className="text-base font-semibold">{name}</h2>
                <Badge tone={connected ? 'good' : 'neutral'}>{connected ? 'Connected' : 'Not connected'}</Badge>
            </div>
            {connected && !editing ? (
                <>
                    <p className="text-ink-2">Your key is stored encrypted and is not shown again.</p>
                    <div className="flex flex-wrap gap-2">
                        <button type="button" className={secondaryButtonClass} onClick={() => setEditing(true)}>
                            Replace the key
                        </button>
                        <button type="button" className={secondaryButtonClass} onClick={remove}>
                            Delete
                        </button>
                    </div>
                </>
            ) : (
                <Form
                    action={`/accounts/${id}`}
                    method="post"
                    options={{ preserveScroll: true }}
                    resetOnSuccess
                    onSuccess={() => setEditing(false)}
                    className="flex flex-col gap-3"
                >
                    {({ errors, processing }) => (
                        <>
                            {fields.map((field) => (
                                <Field key={field.name} label={field.label} error={errors[field.name]}>
                                    <Input field={field} shops={shops} />
                                </Field>
                            ))}
                            <p className="text-ink-3">
                                Get a key at{' '}
                                <a href={keys_at} target="_blank" rel="noreferrer" className={linkClass}>
                                    {new URL(keys_at).host}
                                </a>
                            </p>
                            <div className="flex flex-wrap gap-2">
                                <button type="submit" disabled={processing} className={buttonClass}>
                                    {processing ? 'Saving…' : connected ? 'Save the new key' : 'Connect'}
                                </button>
                                {connected && (
                                    <button
                                        type="button"
                                        className={secondaryButtonClass}
                                        onClick={() => setEditing(false)}
                                    >
                                        Cancel
                                    </button>
                                )}
                            </div>
                        </>
                    )}
                </Form>
            )}
        </section>
    );
}

function Input({ field, shops }: { field: DistributorField; shops: string[] }) {
    if (field.name === 'store') {
        return (
            <select name="store" defaultValue={field.default ?? undefined} className={inputClass}>
                {shops.map((shop) => (
                    <option key={shop}>{shop}</option>
                ))}
            </select>
        );
    }
    return (
        <input
            // A password manager must not offer the login of this site for a distributor's key.
            type={field.secret ? 'password' : 'text'}
            autoComplete={field.secret ? 'new-password' : 'off'}
            name={field.name}
            required={field.required}
            placeholder={field.default ?? undefined}
            className={inputClass}
        />
    );
}
