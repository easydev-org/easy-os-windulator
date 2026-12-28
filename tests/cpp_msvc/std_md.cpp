// MSVC C++ runtime contract for dynamic CRT (/MD): the binary imports the
// C++ standard library from MSVCP140.dll (iostream/stringstream, std::thread /
// mutex / condition_variable, exceptions, __declspec(thread) TLS).
#include <string>
#include <vector>
#include <map>
#include <set>
#include <unordered_map>
#include <algorithm>
#include <cstdio>
#include <sstream>
#include <iostream>
#include <iomanip>
#include <exception>
#include <stdexcept>
#include <thread>
#include <mutex>
#include <condition_variable>
#include <memory>
#include <functional>
#include <numeric>

__declspec(thread) int tls_counter = 40;

int main() {
    tls_counter += 1;
    std::string s = "hello"; s += " world"; s = s.substr(0, 5);
    std::wstring ws = L"wide"; ws += L"str";
    std::vector<int> v{5, 3, 1, 4, 2}; std::sort(v.begin(), v.end());
    std::map<std::string, int> m; m["a"] = 1; m["b"] = 2;
    std::set<int> st{1, 2, 3};
    std::unordered_map<std::string, int> um; um["x"] = 9;
    std::ostringstream os; os << s << ":" << v[0] << m["b"] << um["x"] << ws.size();
    std::stringstream ss("12 34"); int a = 0, b = 0; ss >> a >> b;
    std::stringstream out; out << "x" << 7;
    std::ostringstream fmt;
    fmt << std::hex << 255 << "|" << std::dec << 42 << "|" << std::setw(4) << 7;
    std::mutex mx; std::condition_variable cv; int tc = 0;
    std::thread t([&] {
        std::lock_guard<std::mutex> g(mx); tc = 7; cv.notify_one();
    });
    { std::unique_lock<std::mutex> lk(mx); cv.wait(lk, [&] { return tc == 7; }); }
    t.join();
    auto p = std::make_shared<std::string>("shared");
    std::function<int(int)> fn = [](int x) { return x * 2; };
    int caught = 0;
    try { throw std::runtime_error("boom"); }
    catch (const std::exception& e) { caught = (e.what()[0] == 'b') ? 1 : 0; }
    std::cout << "md " << out.str() << std::endl;
    std::cerr << "err " << 5 << std::endl;
    printf("std=%s a=%d sum=%d tc=%d p=%s fn=%d caught=%d fmt=%s tls=%d\n",
           os.str().c_str(), a, std::accumulate(v.begin(), v.end(), 0), tc,
           p->c_str(), fn(21), caught, fmt.str().c_str(), tls_counter);
    return 0;
}
