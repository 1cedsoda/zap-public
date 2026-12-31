declare module 'occt-import-js' {
    export type OcctMesh = {
        name: string;
        color?: [number, number, number];
        attributes: { position: { array: number[] }; normal?: { array: number[] } };
        index: { array: number[] };
    };

    export type OcctResult = { success: boolean; meshes: OcctMesh[] };

    export type Occt = {
        ReadStepFile(content: Uint8Array, params: Record<string, unknown> | null): OcctResult;
    };

    export default function occtimportjs(module?: { locateFile?: (path: string) => string }): Promise<Occt>;
}
