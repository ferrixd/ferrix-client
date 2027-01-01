import QtQuick
import QtQuick.Layouts
import "."

// Asks before a link from outside leads to a server or a channel.
Dialog {
    id: dialog

    property var place: null
    /// The networks with this server, and the one to use.
    property var networks: []
    property int chosen: 0
    readonly property string names: place ? place.channels.map(channel => channel.name).join(", ") : ""

    signal networkWanted(var place)

    title: qsTr("Open a link")
    preferredWidth: 460

    function begin(place) {
        dialog.place = place;
        networks = [];
        for (let i = 0; i < Ferrix.networks.size(); i++) {
            const row = Ferrix.row(Ferrix.networks, i);
            if (row.config.host.toLowerCase() === place.host)
                networks.push(row);
        }
        if (!networks.length) {
            networkWanted(place);
            return;
        }
        chosen = networks[0].id;
        networksChanged();
        open();
    }
    function go() {
        for (const channel of place.channels)
            Ferrix.ask("send", { id: chosen + "/", text: "/join " + channel.name + (channel.key ? " " + channel.key : "") });
        if (!place.channels.length)
            Ferrix.ask("open", { id: chosen + "/" });
        close();
    }

    Label {
        Layout.fillWidth: true
        text: dialog.names ? qsTr("The link leads to %1 on %2.").arg(dialog.names).arg(dialog.place.host) : dialog.place ? qsTr("The link leads to %1.").arg(dialog.place.host) : ""
    }
    Choice {
        visible: dialog.networks.length > 1
        label: qsTr("With")
        value: dialog.chosen
        options: dialog.networks.map(network => ({ value: network.id, name: network.config.account || network.config.nick }))
        onChosen: value => dialog.chosen = value
    }

    buttons: [
        TextButton { text: qsTr("Cancel"); onClicked: dialog.close() },
        TextButton { text: dialog.names ? qsTr("Join") : qsTr("Open"); kind: "primary"; onClicked: dialog.go() }
    ]
}
