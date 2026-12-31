import { Table, Td } from '@/components/ui';
import { PIN_TYPES } from '@/lib/names';
import { PinName } from '@/render';
import type { PinRow } from '@/types/views';

type Props = { pins: PinRow[]; marked: string[]; onPick: (pin: string) => void };

export default function Pins({ pins, marked, onPick }: Props) {
    const functions = pins.some((pin) => pin.functions.length > 0);
    const descriptions = pins.some((pin) => pin.description !== '');
    const datasheet = pins.some((pin) => pin.in_datasheet);
    const symbol = pins.some((pin) => pin.in_symbol);
    return (
        <div className="max-h-[32rem] overflow-y-auto rounded-md">
            <Table
                label="Pins"
                head={[
                    'Pin',
                    'Pad',
                    'Name',
                    'Type',
                    ...(functions ? ['Other functions'] : []),
                    ...(descriptions ? ['Description'] : []),
                ]}
            >
                {pins.map((pin) => {
                    const active = marked.includes(pin.number);
                    return (
                        <tr key={pin.number} id={`pin-${pin.number}`} className={active ? 'bg-accent-soft' : undefined}>
                            <Td>
                                <button
                                    type="button"
                                    aria-pressed={active}
                                    title="Show in the drawings"
                                    onClick={() => onPick(pin.number)}
                                    className="-my-1 min-w-8 rounded px-1.5 py-1 text-left font-medium text-accent tabular-nums hover:bg-sunken"
                                >
                                    {pin.number}
                                </button>
                            </Td>
                            <Td className="tabular-nums">
                                {pin.pads.join(', ') || (
                                    <span className="text-ink-3">{symbol ? 'None' : 'Not known'}</span>
                                )}
                            </Td>
                            <Td className="font-medium">
                                <PinName name={pin.name} />
                                {pin.datasheet_name && (
                                    <span className="block text-xs font-normal text-warn">
                                        Datasheet: <PinName name={pin.datasheet_name} />
                                    </span>
                                )}
                                {symbol && !pin.in_symbol && (
                                    <span className="block text-xs font-normal text-warn">Not in the symbol</span>
                                )}
                                {datasheet && !pin.in_datasheet && (
                                    <span className="block text-xs font-normal text-warn">Not in the datasheet</span>
                                )}
                            </Td>
                            <Td className="whitespace-nowrap text-ink-2">
                                {pin.pin_type ? PIN_TYPES[pin.pin_type] : PIN_TYPES.unspecified}
                            </Td>
                            {functions && <Td className="min-w-40 text-ink-2">{pin.functions.join(', ')}</Td>}
                            {descriptions && <Td className="min-w-48 text-ink-2">{pin.description}</Td>}
                        </tr>
                    );
                })}
            </Table>
        </div>
    );
}
