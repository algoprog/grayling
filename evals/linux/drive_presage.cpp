// Drives Presage (libpresage 0.9.1, Debian) as a program that completes words would be: its own C++ API, as presage_demo does.
//
// Input (stdin), one text a line:  <database language: en|es|it>\t<text>
// Output (stdout), for every text and every n (characters typed, 0 .. length-1):
//   n \t milliseconds of predict() \t Presage's prefix \t completion 1 \t completion 2 ...
// where each completion is what Presage::completion() gives for a prediction (what the program puts in after the typed beginning of
// the word, as presage_demo does); drive_presage.py puts the typed beginning before it. A line "#text" precedes each text.
//
// Settings (the program's own, Debian's /etc/presage.xml): 6 suggestions, the default predictors (default n-gram database of the
// language, user n-gram database, recency, abbreviation expansion). Changed: ONLINE_LEARNING no and the user's database in a scratch
// HOME, so that nothing is learnt from the texts; the database file and abbreviations of the language.
#include <presage.h>
#include <chrono>
#include <cstdio>
#include <iostream>
#include <string>
#include <vector>

struct Box : public PresageCallback {
    std::string past;
    std::string get_past_stream() const override { return past; }
    std::string get_future_stream() const override { return ""; }
};

static std::vector<size_t> char_offsets(const std::string& s) {
    std::vector<size_t> o;
    for (size_t i = 0; i < s.size(); i++)
        if ((static_cast<unsigned char>(s[i]) & 0xC0) != 0x80) o.push_back(i);
    o.push_back(s.size());
    return o;
}

int main(int argc, char** argv) {
    const std::string config = argc > 1 ? argv[1] : "/etc/presage.xml";
    std::string line;
    while (std::getline(std::cin, line)) {
        size_t tab = line.find('\t');
        if (tab == std::string::npos) continue;
        std::string lang = line.substr(0, tab), text = line.substr(tab + 1);
        Box box;
        Presage presage(&box, config);
        presage.config("Presage.Predictors.DefaultSmoothedNgramPredictor.DBFILENAME", "/usr/share/presage/database_" + lang + ".db");
        presage.config("Presage.Predictors.DefaultAbbreviationExpansionPredictor.ABBREVIATIONS", "/usr/share/presage/abbreviations_" + lang + ".txt");
        std::cout << "#text\n";
        std::vector<size_t> off = char_offsets(text);
        for (size_t n = 0; n + 1 < off.size(); n++) {
            box.past = text.substr(0, off[n]);
            auto t0 = std::chrono::steady_clock::now();
            std::vector<std::string> pred;
            std::vector<std::string> out;
            try {
                pred = presage.predict();
                std::string prefix = presage.prefix();
                out.push_back(prefix);
                for (auto& p : pred) out.push_back(presage.completion(p));
            } catch (std::exception& e) {
                std::cout << "#error\t" << e.what() << "\n";
            }
            double ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t0).count();
            std::cout << n << "\t" << ms;
            for (auto& s : out) std::cout << "\t" << s;
            std::cout << "\n";
        }
        std::cout.flush();
    }
    return 0;
}
