import { Form } from '@inertiajs/react';

import { Field, buttonClass, inputClass, textareaClass } from '@/components/ui';

/** Whether a number that only a datasheet names is a part. Confirming it makes the part. */
export default function MentionDecision({ id, number }: { id: string; number: string }) {
    return (
        <Form
            action="/review"
            method="post"
            options={{ preserveScroll: true }}
            resetOnSuccess
            className="flex flex-col gap-3"
        >
            {({ errors, processing }) => (
                <>
                    <input type="hidden" name="subject" value={id} />
                    <input type="hidden" name="property" value="mention" />
                    <Field label="Decision" error={errors.action}>
                        <select name="action" className={inputClass}>
                            <option value="accept">{number} can be ordered</option>
                            <option value="reject">There is no such part</option>
                        </select>
                    </Field>
                    <Field label="Reason" error={errors.reason}>
                        <textarea
                            name="reason"
                            rows={3}
                            required
                            className={textareaClass}
                            placeholder="Listed on the manufacturer’s product page"
                        />
                    </Field>
                    <button type="submit" disabled={processing} className={buttonClass}>
                        {processing ? 'Saving…' : 'Save the decision'}
                    </button>
                </>
            )}
        </Form>
    );
}
