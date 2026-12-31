use super::*;

#[test]
fn documents_options_and_variants() {
    let text = "\u{feff}[Design]\r\nVersion=1.0\r\nHierarchyMode=4\r\nPowerPortNamesTakePriority=1\r\n\
        ChannelDesignatorFormatString=$Component$ChannelAlpha\r\n[Document1]\r\nDocumentPath=sch\\Top.SchDoc\r\n\
        [Parameter1]\r\nName=Rev\r\nValue=B\r\n[ProjectVariant1]\r\nDescription=48V\r\nVariationCount=2\r\n\
        Variation10=Designator=C1|Kind=2|AlternatePart=|AltLibLink_DesignItemID=CAP 1u\r\n\
        Variation2=Designator=R5|UniqueId=\\A|Kind=1|AlternatePart=\r\n\
        ParamVariation1=ParameterName=Comment|VariantValue=10k\r\nParamDesignator1=R6\r\n";
    let p = Project::parse(text.as_bytes());
    assert_eq!(p.documents, ["sch/Top.SchDoc"]);
    assert_eq!(p.scope, Scope::Strict);
    assert!(p.power_first && !p.number_local_nets);
    assert_eq!(p.channel_format, "$Component$ChannelAlpha");
    assert_eq!(p.parameters, [("Rev".to_owned(), "B".to_owned())]);
    let v = &p.variants[0];
    assert_eq!(v.name, "48V");
    let changes: Vec<_> = v
        .changes
        .iter()
        .map(|c| (c.designator.as_str(), c.fitting, c.part.as_str()))
        .collect();
    assert_eq!(
        changes,
        [
            ("R5", Fitting::NotFitted, ""),
            ("C1", Fitting::Alternate, "CAP 1u")
        ]
    );
    assert_eq!(
        v.parameters,
        [("R6".to_owned(), "Comment".to_owned(), "10k".to_owned())]
    );
}
