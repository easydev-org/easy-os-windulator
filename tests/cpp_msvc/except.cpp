// MSVC C++ exception/RTTI breadth (/MD): exception_ptr, nested exceptions,
// rethrow, catch(...), polymorphic dynamic_cast, custom exception classes.
#include <exception>
#include <stdexcept>
#include <string>
#include <typeinfo>
#include <cstdio>
#include <iostream>

struct Base { virtual ~Base() {} virtual int id() const { return 1; } };
struct Derived : Base { int id() const override { return 2; } };
struct MyErr : std::runtime_error { int code; MyErr(const std::string& s, int c) : std::runtime_error(s), code(c) {} };

static std::exception_ptr g_ep;
static void thrower() { throw MyErr("deep", 7); }
static void capture() { try { thrower(); } catch (...) { g_ep = std::current_exception(); } }

int main() {
    capture();
    int rethrown = 0;
    try { std::rethrow_exception(g_ep); }
    catch (const MyErr& e) { rethrown = e.code; }
    int nested = 0;
    try { std::throw_with_nested(std::runtime_error("outer")); }
    catch (const std::exception& e) {
        nested = 1;
        try { std::rethrow_if_nested(e); } catch (const std::exception& n) { nested = std::string(n.what()) == "outer" ? 2 : 3; }
    }
    Base* b = new Derived();
    Derived* d = dynamic_cast<Derived*>(b);
    bool rtti = (d != nullptr) && (b->id() == 2) && (std::string(typeid(*b).name()).find("Derived") != std::string::npos);
    int any = 0;
    try { throw 42; } catch (...) { any = 1; }
    bool ep_ok = (bool)g_ep;
    std::cout << "except rethrown=" << rethrown << " nested=" << nested << " rtti=" << (rtti ? 1 : 0)
              << " any=" << any << " ep=" << (ep_ok ? 1 : 0) << std::endl;
    delete b;
    return 0;
}
