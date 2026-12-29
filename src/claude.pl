# Usage: check|add|remove NAME FILE. Keep the SSH connection NAME in the list of Claude
# Desktop, `sshConfigs` in the settings.json of Claude Code. Exits 0 when done or, for `check`,
# when it is there; 1 when it is not; 2 when the file is not one this can change safely.
# Runs inside the script `connect` prints; see apps.sh for what it must not contain.
use strict;
use warnings;
use JSON::PP;
use Cwd qw(abs_path);

my ($do, $name, $file) = @ARGV;
my $entry = qq({"id": "$name", "name": "$name", "sshHost": "$name"});
my $json = JSON::PP->new->utf8->canonical;

my $text = "";
if (-e $file) {
    $file = abs_path($file);
    open(my $in, "<:raw", $file) or exit 2;
    local $/;
    $text = <$in> // "";
}
my $want = $text =~ /^\s*$/ ? {} : eval { $json->decode($text) };
exit 2 unless ref $want eq "HASH";
my $list = $want->{sshConfigs} // [];
exit 2 unless ref $list eq "ARRAY";
my $is_ours = sub { ref $_[0] eq "HASH" && ($_[0]{sshHost} // "") eq $name };
my $there = grep { $is_ours->($_) } @$list;
exit($there ? 0 : 1) if $do eq "check";
exit 0 if ($do eq "add") == ($there > 0);

# Edit the text, so the rest of the file keeps its order and layout.
my $new = $text;
if ($do eq "add") {
    if (!%$want) {
        $new = qq({\n  "sshConfigs": [$entry]\n}\n);
    } elsif ($want->{sshConfigs}) {
        my $more = @$list ? ", " : "";
        $new =~ s/("sshConfigs"\s*:\s*[[]\s*)/$1$entry$more/;
    } else {
        $new =~ s/^(\s*[{]\s*)/$1"sshConfigs": [$entry],\n  /;
    }
    $want->{sshConfigs} = [$json->decode($entry), @$list];
} else {
    $new =~ s/"sshConfigs"\s*:\s*[[]\s*\Q$entry\E\s*[]]\s*,?\s*//
        or $new =~ s/\Q$entry\E\s*,\s*//
        or $new =~ s/\s*,\s*\Q$entry\E//;
    my @rest = grep { !$is_ours->($_) } @$list;
    if (@rest) { $want->{sshConfigs} = [@rest]; } else { delete $want->{sshConfigs}; }
}
# Write only if the text now says exactly what it should.
my $got = eval { $json->decode($new) };
exit 2 unless $got && $json->encode($got) eq $json->encode($want);

my $save = sub {
    my ($path, $body, $mode) = @_;
    open(my $out, ">:raw", $path) or exit 2;
    chmod $mode, $path;
    print $out $body or exit 2;
    close($out) or exit 2;
};
(my $dir = $file) =~ s{/[^/]*$}{};
-d $dir or mkdir $dir or exit 2;
my $mode = -e $file ? (stat $file)[2] & 07777 : 0600;
$save->("$file.before-dungeon", $text, $mode) if -e $file;
$save->("$file.dungeon-new", $new, $mode);
rename "$file.dungeon-new", $file or exit 2;
