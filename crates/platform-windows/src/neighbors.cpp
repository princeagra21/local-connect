#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <iphlpapi.h>
#include <icmpapi.h>
#include <windns.h>
#include <algorithm>
#include <vector>

// Feed the UI from Windows' per-interface IPv4 neighbor table. Never export
// hardware addresses or treat a permanent (Hyper-V) entry as proof of life.
struct LocalNeighbor
{
    unsigned ip, dns, state;
};

static unsigned address(const SOCKET_ADDRESS &a)
{
    if (!a.lpSockaddr || a.lpSockaddr->sa_family != AF_INET || a.iSockaddrLength < sizeof(sockaddr_in))
        return 0;
    return ntohl(reinterpret_cast<const sockaddr_in *>(a.lpSockaddr)->sin_addr.s_addr);
}

extern "C" unsigned lc_neighbors(unsigned index, unsigned source, unsigned prefix, bool isVirtual, LocalNeighbor *out, unsigned cap)
{
    if (prefix < 8 || prefix > 30)
        return 0;
    const auto mask = ~0u << (32 - prefix);
    ULONG len = 16384;
    std::vector<BYTE> buf(len);
    auto adapters = reinterpret_cast<PIP_ADAPTER_ADDRESSES>(buf.data());
    const auto flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    auto status = GetAdaptersAddresses(AF_INET, flags, nullptr, adapters, &len);
    if (status == ERROR_BUFFER_OVERFLOW && len <= 4 * 1024 * 1024)
    {
        buf.resize(len);
        adapters = reinterpret_cast<PIP_ADAPTER_ADDRESSES>(buf.data());
        status = GetAdaptersAddresses(AF_INET, flags, nullptr, adapters, &len);
    }
    if (status != NO_ERROR)
        return 0;
    bool current = false;
    unsigned dns = 0;
    std::vector<unsigned> skip;
    for (auto a = adapters; a; a = a->Next)
    {
        for (auto u = a->FirstUnicastAddress; u; u = u->Next)
        {
            auto ip = address(u->Address);
            skip.push_back(ip);
            if (a->IfIndex == index && ip == source && u->OnLinkPrefixLength == prefix && a->OperStatus == IfOperStatusUp)
                current = true;
        }
        if (a->IfIndex != index)
            continue;
        // In a guest, the host itself can be the Hyper-V NAT gateway.
        if (!isVirtual)
            for (auto g = a->FirstGatewayAddress; g; g = g->Next)
                skip.push_back(address(g->Address));
        for (auto d = a->FirstDnsServerAddress; d && !dns; d = d->Next)
        {
            auto server = address(d->Address);
            if (server != source && (server & mask) == (source & mask))
                dns = server;
        }
    }
    if (!current)
        return 0;
    PMIB_IPNET_TABLE2 table = nullptr;
    if (GetIpNetTable2(AF_INET, &table) != NO_ERROR)
        return 0;
    unsigned count = 0;
    for (ULONG i = 0; i < table->NumEntries && count < cap; ++i)
    {
        const auto &r = table->Table[i];
        if (r.InterfaceIndex != index || (!isVirtual && r.IsRouter) || r.IsUnreachable || r.PhysicalAddressLength != 6 ||
            (r.PhysicalAddress[0] & 1) || r.State < NlnsProbe || r.State > NlnsPermanent ||
            std::all_of(r.PhysicalAddress, r.PhysicalAddress + 6, [](BYTE b) { return b == 0; }))
            continue;
        const auto ip = ntohl(r.Address.Ipv4.sin_addr.s_addr);
        if ((ip & mask) != (source & mask) || !(ip & ~mask) || (ip | mask) == ~0u ||
            std::find(skip.begin(), skip.end(), ip) != skip.end())
            continue;
        out[count++] = {ip, dns, r.State == NlnsReachable ? 1u : r.State == NlnsPermanent ? 2u : 0u};
    }
    FreeMibTable(table);
    return count;
}

// Let the Windows network stack populate its neighbor table on a small
// trusted LAN. Never follow a gateway or route to a different interface.
// Echo is optional. Only the OS table feeds the UI, including ICMP-blocked PCs.
extern "C" void lc_touch_lan(unsigned index, unsigned source, unsigned dest)
{
    SOCKADDR_INET from{}, to{}, chosen{};
    from.Ipv4.sin_family = to.Ipv4.sin_family = AF_INET;
    from.Ipv4.sin_addr.s_addr = htonl(source);
    to.Ipv4.sin_addr.s_addr = htonl(dest);
    MIB_IPFORWARD_ROW2 route{};
    if (source == dest || (source >> 8) != (dest >> 8) ||
        GetBestRoute2(nullptr, index, &from, &to, 0, &route, &chosen) != NO_ERROR ||
        route.InterfaceIndex != index || route.NextHop.Ipv4.sin_addr.s_addr != 0 ||
        chosen.Ipv4.sin_addr.s_addr != from.Ipv4.sin_addr.s_addr)
        return;
    HANDLE h = IcmpCreateFile();
    if (h == INVALID_HANDLE_VALUE)
        return;
    IP_OPTION_INFORMATION options{};
    options.Ttl = 1;
    BYTE data[4]{};
    alignas(ICMP_ECHO_REPLY) BYTE reply[sizeof(ICMP_ECHO_REPLY) + sizeof(data) + 16]{};
    IcmpSendEcho2Ex(h, nullptr, nullptr, nullptr, htonl(source), htonl(dest), data, sizeof(data), &options, reply,
                    sizeof(reply), 180);
    IcmpCloseHandle(h);
}

// A short display hint only. Use the adapter's on-link DNS server with
// recursion disabled, or link-local multicast when there is no local DNS.
extern "C" bool lc_neighbor_name(unsigned ip, unsigned dns, unsigned index, wchar_t *out, unsigned capacity)
{
    wchar_t question[64]{};
    swprintf_s(question, L"%u.%u.%u.%u.in-addr.arpa.", ip & 255, (ip >> 8) & 255, (ip >> 16) & 255, ip >> 24);
    DNS_QUERY_REQUEST request{};
    request.Version = DNS_QUERY_REQUEST_VERSION1;
    request.QueryName = question;
    request.QueryType = DNS_TYPE_PTR;
    request.InterfaceIndex = index;
    request.QueryOptions = DNS_QUERY_NO_RECURSION | DNS_QUERY_NO_NETBT | DNS_QUERY_NO_HOSTS_FILE |
                           DNS_QUERY_TREAT_AS_FQDN | (dns ? DNS_QUERY_NO_MULTICAST : DNS_QUERY_MULTICAST_ONLY);
    IP4_ARRAY server{1, {htonl(dns)}};
    DNS_QUERY_RESULT result{};
    result.Version = DNS_QUERY_RESULTS_VERSION1;
    auto rc = dns ? DnsQuery_W(question, DNS_TYPE_PTR, static_cast<DWORD>(request.QueryOptions), &server,
                                &result.pQueryRecords, nullptr)
                  : DnsQueryEx(&request, &result, nullptr);
    if (rc != ERROR_SUCCESS)
        return false;
    bool found = false;
    for (auto r = result.pQueryRecords; r; r = r->pNext)
    {
        if (r->wType != DNS_TYPE_PTR || !r->Data.PTR.pNameHost || r->Flags.S.Section != DnsSectionAnswer)
            continue;
        auto host = r->Data.PTR.pNameHost;
        size_t n = wcscspn(host, L".");
        if (n && n < capacity)
        {
            wmemcpy(out, host, n);
            out[n] = 0;
            found = true;
            break;
        }
    }
    if (result.pQueryRecords)
        DnsRecordListFree(result.pQueryRecords, DnsFreeRecordList);
    return found;
}
