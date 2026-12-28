#include <cstdio>
#include <sstream>
#include <iostream>
#include <fstream>
int main(int argc, char** argv) {
    std::ostringstream os; os << "val=" << 42 << " neg=" << -7;
    std::cout << "cout " << os.str() << std::endl;
    std::ofstream f("/tmp/windulator_cpp_io.txt");
    f << "file line " << argc;
    f.close();
    std::ifstream in("/tmp/windulator_cpp_io.txt");
    std::string line; std::getline(in, line);
    printf("in=%s argv0=%d\n", line.c_str(), argv[0][0] != 0);
    return 0;
}
