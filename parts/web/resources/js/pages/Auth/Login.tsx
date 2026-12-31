import { Form } from '@inertiajs/react';

import { Field, buttonClass, inputClass } from '@/components/ui';
import AppLayout from '@/layouts/AppLayout';

export default function Login() {
    return (
        <AppLayout title="Sign in" bare>
            <div className="mx-auto flex w-full max-w-sm flex-col gap-5 pt-[8vh]">
                <div>
                    <h1 className="text-xl font-semibold tracking-tight">Sign in</h1>
                    <p className="mt-1 text-sm text-ink-2">
                        Only needed for prices from your own distributor accounts and for your own datasheets.
                    </p>
                </div>
                <Form action="/login" method="post" className="flex flex-col gap-4">
                    {({ errors, processing }) => (
                        <>
                            <Field label="Email" error={errors.email}>
                                <input
                                    type="email"
                                    name="email"
                                    autoComplete="username"
                                    required
                                    autoFocus
                                    className={inputClass}
                                />
                            </Field>
                            <Field label="Password" error={errors.password}>
                                <input
                                    type="password"
                                    name="password"
                                    autoComplete="current-password"
                                    required
                                    className={inputClass}
                                />
                            </Field>
                            <button type="submit" disabled={processing} className={buttonClass}>
                                {processing ? 'Signing in…' : 'Sign in'}
                            </button>
                        </>
                    )}
                </Form>
            </div>
        </AppLayout>
    );
}
