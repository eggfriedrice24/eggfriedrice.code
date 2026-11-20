use pretty_assertions::assert_eq;

use crate::no_route::no_route_count;

const SNMP: &str = "Ip: Forwarding DefaultTTL InReceives InHdrErrors InAddrErrors ForwDatagrams \
                    InUnknownProtos InDiscards InDelivers OutRequests OutDiscards OutNoRoutes \
                    ReasmTimeout ReasmReqds ReasmOKs ReasmFails FragOKs FragFails FragCreates \
                    OutTransmits\n\
                    Ip: 1 64 10 0 2 0 0 0 10 10 0 6 0 0 0 0 0 0 0 10\n\
                    Icmp: InMsgs InErrors\n\
                    Icmp: 0 0\n";

const SNMP6: &str = "Ip6InReceives                   \t5\nIp6OutNoRoutes                  \t3\n\
                     Ip6InTooBigErrors               \t0\n";

#[test]
fn the_count_sums_both_families() {
    assert_eq!(no_route_count(SNMP.as_bytes(), SNMP6.as_bytes()), Some(9));
}

#[test]
fn a_file_without_its_counter_is_no_count() {
    assert_eq!(no_route_count(b"", SNMP6.as_bytes()), None);
    assert_eq!(no_route_count(SNMP.as_bytes(), b"Ip6InReceives 5\n"), None);
    let no_values = SNMP.lines().take(1).collect::<Vec<_>>().join("\n");
    assert_eq!(no_route_count(no_values.as_bytes(), SNMP6.as_bytes()), None);
}

#[test]
fn a_huge_count_is_cut_to_u32() {
    let six = format!("Ip6OutNoRoutes {}\n", u64::MAX);
    assert_eq!(no_route_count(SNMP.as_bytes(), six.as_bytes()), Some(u32::MAX));
}
