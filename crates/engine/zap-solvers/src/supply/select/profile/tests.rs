use super::Inventory;

#[test]
fn inventory_reads_csv() {
    let inv = Inventory::from_csv(
        "# on the shelf\nMPN, Quantity, Manufacturer\nRC0402FR-0710KL,500,Yageo\nX1,3,\n",
    )
    .expect("csv");
    let read = inv
        .items
        .iter()
        .map(|i| (i.mpn.as_str(), i.manufacturer.as_str(), i.quantity));
    let read: Vec<_> = read.collect();
    assert_eq!(read, [("RC0402FR-0710KL", "Yageo", 500), ("X1", "", 3)]);
    let bad = Inventory::from_csv("mpn,quantity\nA,lots\n").map(|_| ());
    assert_eq!(bad.expect_err("quantity").code(), "supply.inventory_syntax");
}
